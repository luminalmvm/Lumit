use super::*;

impl CompositionReference {
    /// The **shape every animated mask is actually showing** at `frame`, so the
    /// Viewer can draw a keyed mask's wireframe where the picture has it rather
    /// than where its still path used to be.
    ///
    /// A shape layer's keyed paths are listed too, by item id, for the same
    /// reason: the picture draws them at the frame, not as they were drawn.
    ///
    /// Only masks that carry path keys are listed — a still mask's own
    /// vertices already say where it is, and sending them again would put the
    /// whole document through here on every frame. An empty answer, which is
    /// the ordinary case, means "nothing moved; use what you have".
    ///
    /// Evaluated engine-side on purpose: interpolating two paths means
    /// reconciling vertex counts by splitting cubics, and a second
    /// implementation of that in Dart would drift from the one that draws the
    /// pixels — the wireframe would stop matching the mask it describes.
    #[frb(sync)]
    pub fn animated_mask_paths_at(
        &self,
        frame: i64,
    ) -> Result<Vec<BridgeAnimatedMaskPath>, BridgeError> {
        let comp = self.composition()?;
        // Not clamped at zero: a layer may start before the composition, and
        // its masks are keyed on its own clock either way.
        let time = comp
            .frame_rate
            .time_of_frame(frame)
            .map_err(|_| BridgeError::InvalidTime)?;
        let at = time.0.to_f64();
        let clocks = lumit_core::group::retime::GroupClocks::new(&comp);
        let context = lumit_core::model::comp_context(&self.document()?, &comp, at);
        let _on = lumit_core::expression::OnLayer::at(context, at);
        let mut out = Vec::new();
        for layer in &comp.layers {
            // A mask lives on its layer's clock, as every other property does.
            let local = clocks.local_time(layer, at);
            let mut push =
                |owner: Uuid, id: Uuid, path: &lumit_core::mask::BezierPath, art_shift| {
                    out.push(BridgeAnimatedMaskPath {
                        layer: owner,
                        mask: id,
                        vertices: path
                            .vertices
                            .iter()
                            .map(|v| crate::api::layer::BridgeVertex {
                                x: v.pos.0,
                                y: v.pos.1,
                                tan_in_x: v.tan_in.0,
                                tan_in_y: v.tan_in.1,
                                tan_out_x: v.tan_out.0,
                                tan_out_y: v.tan_out.1,
                            })
                            .collect(),
                        art_shift,
                    });
                };
            for mask in &layer.masks {
                if !mask.path_keys.is_empty() {
                    push(layer.id, mask.id, &mask.path_at(local), (0.0, 0.0));
                }
            }
            if let lumit_core::model::LayerKind::Sequence { clips } = &layer.kind {
                use lumit_core::sequence::{shown_at, Shown};
                let mut visit = |clip: &lumit_core::sequence::Clip| {
                    let at = local - clip.place_start.to_f64();
                    for mask in clip.masks.iter().filter(|m| !m.path_keys.is_empty()) {
                        push(clip.id, mask.id, &mask.path_at(at), (0.0, 0.0));
                    }
                };
                match shown_at(clips, local) {
                    Shown::One { clip, .. } => visit(clip),
                    Shown::Two {
                        outgoing, incoming, ..
                    } => {
                        visit(outgoing);
                        visit(incoming);
                    }
                    Shown::Nothing => {}
                }
            }
            if let lumit_core::model::LayerKind::Shape { contents } = &layer.kind {
                let mut shift = None;
                for item in lumit_core::shape::modifier::items(contents) {
                    if item.path_is_animated() {
                        let shift = *shift
                            .get_or_insert_with(|| lumit_core::model::art_shift(layer, local));
                        push(layer.id, item.id, &item.path_at(local), shift);
                    }
                }
                if shift.is_none() {
                    let shift = lumit_core::model::art_shift(layer, local);
                    if shift != (0.0, 0.0) {
                        let none = lumit_core::mask::BezierPath {
                            vertices: Vec::new(),
                            closed: false,
                        };
                        push(layer.id, Uuid::nil(), &none, shift);
                    }
                }
            }
        }
        Ok(out)
    }

    #[frb(sync)]
    pub fn get_layers(&self) -> Result<Vec<LayerReference>, BridgeError> {
        Ok(self
            .composition()?
            .layers
            .iter()
            .map(|i| LayerReference::new(self.project, self.id, i.id))
            .collect())
    }

    /// Hand a render request to the worker.
    ///
    /// Requests are not queued up behind each other: the worker drains its
    /// channel to the newest before rendering, so asking faster than it can
    /// render simply drops the frames in between rather than working through a
    /// backlog nothing will ever see. That is also why no request carries a
    /// generation — one worker thread renders sequentially and publishes down one
    /// stream, so responses arrive in the order they were asked for and the last
    /// one is always the newest. (The `TODO` that used to sit here asked for
    /// generations to stop out-of-order frames; with the queue coalescing and a
    /// single worker there is no out-of-order case for them to fix.)
    #[frb(ignore)]
    pub(crate) fn dispatch(&self, request: WorkerRequest) -> Result<(), BridgeError> {
        let p = self.project()?;
        let p = p.read().map_err(|_| BridgeError::ReadFailed)?;

        let Some(sender) = &p.sender else {
            return Err(BridgeError::InvalidWorkerState);
        };

        sender.send(request).map_err(|err| {
            note!("Error while requesting render: {err:?}");
            BridgeError::InvalidWorkerState
        })
    }

    /// Ask for `frame` at `scale` — 1.0 meaning "shown at comp resolution".
    /// Below 1.0 the engine decodes and composites smaller, which is how a
    /// Viewer that is not filling the screen stays cheap.
    ///
    /// `prefix` is the Viewer's "at effect" chip: the layer whose
    /// effect stack to cut short and the effect to stop after, or `None` for
    /// the picture as the document has it. It rides *this* request rather than
    /// having a call of its own, so turning the chip on or off costs the one
    /// render it was always going to cost — and the worker latches it, so the
    /// drags, the playback and the idle fill that follow show the same picture
    /// without each growing a parameter.
    /// `view` names which Viewer view asked (docs/impl/multi-viewer.md §2.1).
    /// The worker latches it, so the drag previews and the idle work that
    /// follow serve the same view without each growing a parameter.
    /// `active` says it is the view being worked in, which the idle fill, the
    /// cache bar and the drags follow.
    #[allow(clippy::too_many_arguments)]
    #[frb(sync)]
    pub fn render_frame(
        &self,
        frame: u64,
        scale: f32,
        mode: BridgePlaybackMode,
        prefix: Option<crate::api::state::prefix::BridgePrefixPoint>,
        view: u32,
        active: bool,
        play_scale: Option<f32>,
    ) -> Result<(), BridgeError> {
        self.dispatch(RenderComp(RenderCompRequest {
            comp: self.clone(),
            frame,
            scale,
            play_scale: play_scale.unwrap_or(scale),
            mode,
            prefix,
            view,
            active,
        }))
    }

    /// Play from `from` at this comp's own rate, with sound.
    ///
    /// The frontend calls this and then paints whatever frames arrive: each one
    /// says which frame it is, so the transport and the playhead follow the
    /// picture rather than predicting it. Playback stops when the frontend says
    /// so ([`Self::stop_playback`]) or when it runs off the end, which arrives as
    /// `WorkerResponse::PlaybackEnded`.
    ///
    /// The sound is started here too, so "play" is one call rather than a pair
    /// the frontend has to keep in step — in BOTH modes. Every-frame used to
    /// play silent outright, which was coarser than it needed to be: sound
    /// plays while rendering keeps the comp's rate (which, cached, it mostly
    /// does now), and the worker PAUSES it if the picture falls genuinely
    /// behind — a paused track is honest, a drifting one is a lie in sync's
    /// clothing. Timestretch-to-match is a recorded "later".
    ///
    /// `mode` comes from the frontend because it is a user *setting*, kept in the
    /// workspace file the frontend owns — stating it is not deciding anything.
    ///
    /// `reverse` plays the leg backwards from `from` to frame zero, silent:
    /// the loop modes are the frontend's, and a ping-pong asks for every
    /// other leg reversed. The frame given is shown first in both directions,
    /// so a ping-pong turns at the end minus one.
    ///
    /// `speed` is how many times the comp's rate the leg runs at, 1 for
    /// ordinary playback.
    ///
    /// `slow` is how many times slower than the comp's rate the leg plays,
    /// 1 for its own: the Viewer's playback speed. Every frame is shown, and
    /// the sound is slowed with its pitch kept.
    ///
    /// `until` is the frame the leg ends on, the end of the work area going
    /// forwards and its start going back. Nothing past it is composited.
    /// `None` runs to the end of the composition.
    #[allow(clippy::too_many_arguments)]
    #[frb(sync)]
    pub fn play(
        &self,
        from: u64,
        scale: f32,
        mode: BridgePlaybackMode,
        view: u32,
        reverse: bool,
        speed: u32,
        shuttle_audio: Option<BridgeShuttleAudio>,
        slow: u32,
        until: Option<u64>,
        loop_from: Option<u64>,
    ) -> Result<(), BridgeError> {
        let shuttle_audio = shuttle_audio.unwrap_or_default();
        let audio = if reverse || speed != 1 {
            crate::api::audio::audio_pause();
            None
        } else {
            // The mix's document is snapshotted HERE, it must be the comp as it
            // was when play was pressed, but the sound is started by the worker,
            // once it has banked a frame or two to start alongside it (the
            // pre-roll, docs/impl/playback-scheduler.md §5). Starting it here meant
            // the sound ran while the first frame was still being composited, and
            // adaptive playback then skipped to catch up: every press of play began
            // with a jump.
            let audio = {
                let state = self.project()?;
                let state = state.read().map_err(|_| BridgeError::ReadFailed)?;
                state.store.snapshot()
            };
            // Building the mix means decoding, which is slow and asynchronous, so it
            // is kicked off HERE rather than after the pre-roll: the decode then
            // overlaps the first renders instead of following them. Only the "now
            // play" waits. A prepare of a mix already loaded is recognised by its
            // signature and costs nothing.
            self.audio_prepare()?;
            Some(audio)
        };

        self.dispatch(WorkerRequest::Play(
            crate::api::worker_thread::PlayRequest {
                comp: self.clone(),
                from,
                mode,
                scale,
                reverse,
                speed,
                shuttle_audio,
                slow,
                until,
                loop_from,
                audio,
                view,
            },
        ))
    }

    /// Set what the Viewer looks *through*, whole: `stops` of exposure and
    /// whether the tone map is engaged (docs/07 §2.2 items 12-13), and
    /// whether the comp's background colour is left out of the composite so
    /// the transparency grid can show through what nothing covers.
    ///
    /// **Preview only.** It moves how every frame the session renderer makes
    /// from here on is composited and display-encoded, and nothing else — no
    /// document, no op, no undo step. An export builds its own renderer and
    /// this is never sent to it, so an export is neutral and draws the
    /// backdrop by construction.
    ///
    /// One call carrying the whole look, so the renderer can never hold half
    /// of one. The frontend follows a *change* with its ordinary request for
    /// the frame under the playhead: a setting changes what the next frame is
    /// made of, and without an ask the picture would not move until something
    /// else did.
    ///
    /// `colour_view` is the OCIO display and view the picture is shown through,
    /// as the two-element list `[display, view]`; anything else —
    /// including omitting it — is the built-in transform. It rides this message
    /// rather than getting one of its own for the reason the rest of the look
    /// does, and **that is the trap to know**: a caller that sends a look
    /// without it has said "no view", not "leave the view alone". The look is
    /// set whole, never in halves, so the frontend holds the chosen view
    /// alongside the exposure and sends all of it every time.
    #[frb(sync)]
    pub fn set_viewer_look(
        &self,
        stops: f64,
        tone_map: bool,
        transparent_background: bool,
        region: Option<Vec<f32>>,
        colour_view: Option<Vec<String>>,
        view: u32,
    ) -> Result<(), BridgeError> {
        // A region arrives as a list because that is what crosses the bridge
        // cleanly; anything that is not four numbers is no region, which is
        // also how "cleared" is said.
        let region = region.and_then(|r| <[f32; 4]>::try_from(r.as_slice()).ok());
        self.dispatch(WorkerRequest::SetViewerLook {
            stops,
            tone_map,
            transparent_background,
            region,
            colour_view: colour_view_pair(colour_view),
            view,
        })
    }

    /// Look at this comp in Viewer view `view` through `pose` rather than its
    /// active camera, or through the active camera again with `None`, and
    /// show its models the `look` way. Panel
    /// state, kept per view like the look, so the frontend sends it whenever a
    /// view's 3D view changes. Export never sees a view.
    ///
    /// A 3D viewport's view is a `draft`, drawn without motion blur, draws its
    /// `ground` into the picture in that colour (`0xAARRGGBB`), and fills a
    /// picture `canvas` comp pixels wide and high round the comp's middle, the
    /// shape of its pane. Zero is the comp's own size.
    #[frb(sync)]
    pub fn set_camera_view(
        &self,
        pose: Option<crate::api::layer::BridgeCameraPose>,
        view: u32,
        draft: bool,
        ground: Option<u32>,
        canvas: (u32, u32),
        look: crate::api::model::BridgeModelLook,
    ) -> Result<(), BridgeError> {
        let channel = |argb: u32, shift| lumit_core::pixels::srgb_decode((argb >> shift) as u8);
        let alpha = |argb: u32| f32::from((argb >> 24) as u8) / 255.0;
        let ground = ground.map(|c| [channel(c, 16), channel(c, 8), channel(c, 0), alpha(c)]);
        self.dispatch(WorkerRequest::SetCameraView {
            comp: self.id,
            pose,
            view,
            draft,
            ground,
            canvas,
            display: look.engine(),
        })
    }

    /// Stop playing, and silence the sound. Harmless when nothing is playing.
    #[frb(sync)]
    pub fn stop_playback(&self) -> Result<(), BridgeError> {
        crate::api::audio::audio_pause();
        self.dispatch(WorkerRequest::StopPlayback)
    }

    /// Ask for up to eight scope traces of `frame`, all from the one picture and
    /// each its own reply: 0 luma waveform, 1 RGB waveform, 2 vectorscope, 3 RGB
    /// histogram, 4 parade, 5 luma histogram, 6 CIE xy, 7 vectorscope at 2x.
    /// `colours` is background, trace, then the R, G and B tints, each `[r, g,
    /// b]`. `view` is the Viewer view whose picture is read.
    #[frb(sync)]
    pub fn render_scope(
        &self,
        frame: u64,
        scale: f32,
        kinds: Vec<u32>,
        colours: Vec<Vec<u8>>,
        view: u32,
    ) -> Result<(), BridgeError> {
        // Five triples, and anything else is a caller bug rather than something
        // to pad out with a colour nobody chose.
        if colours.len() != 5 || colours.iter().any(|c| c.len() != 3) {
            return Err(BridgeError::InvalidScopeColours);
        }
        let kinds = kinds.into_iter().take(8).collect();
        let mut packed = [[0_u8; 3]; 5];
        for (slot, colour) in packed.iter_mut().zip(&colours) {
            slot.copy_from_slice(colour);
        }

        self.dispatch(WorkerRequest::TraceScope(RenderScopeRequest {
            comp: self.clone(),
            frame,
            scale,
            kinds,
            colours: packed,
            view,
        }))
    }

    /// Ask the worker for the pixels under the dropper: a `window × window`
    /// square of `frame` centred on the point `(u, v)` of the picture, each a
    /// fraction from 0 to 1 (docs/07 §6.1).
    ///
    /// **A fraction, not a pixel, and that is the point.** The picture actually
    /// read may be a reduced-resolution preview, so its pixel grid is neither
    /// the composition's nor anything the caller can know in advance. The reply
    /// says which raster it cut from (`width`, `height`) and where in that
    /// raster the window's centre landed, and every pixel the caller then names
    /// is in that same raster. Asking in composition pixels and indexing the
    /// reply with them is a real bug that has been made unwritable here: with a
    /// fitted Viewer the two grids differ by the preview scale, and the
    /// magnifier showed one repeated edge pixel — a flat colour where the
    /// picture should be.
    ///
    /// A window rather than the nine pixels the magnifier shows, because the
    /// pointer moves and the picture does not: the caller reads its grid out of
    /// the window it already holds and asks again only when the pointer nears
    /// the window's edge, the frame changes, or an edit lands.
    ///
    /// `layer` reads that layer **alone** rather than the composite, for a depth
    /// pass that is usually hidden, and `part_ids` its parts as their numbers.
    /// The answer arrives as `WorkerResponse::Sampled`; a frame with nothing to
    /// read publishes nothing, and the magnifier keeps what it had.
    // A dropper read genuinely names that many things.
    #[allow(clippy::too_many_arguments)]
    #[frb(sync)]
    pub fn sample_pixels(
        &self,
        frame: u64,
        u: f64,
        v: f64,
        window: u32,
        scale: f32,
        layer: Option<LayerReference>,
        part_ids: bool,
        view: u32,
    ) -> Result<(), BridgeError> {
        self.dispatch(WorkerRequest::SamplePixels(SamplePixelsRequest {
            comp: self.clone(),
            frame,
            scale,
            u,
            v,
            window,
            layer,
            part_ids,
            view,
        }))
    }

    /// One small still of this composition at `frame`, its longest edge
    /// `max_edge` pixels — the picture a project's welcome row carries.
    ///
    /// **Why a still may cross when a frame may not.** Zero-copy is the only
    /// Viewer transport: a composition frame reaches the frontend as a
    /// texture handle, and the read-back path was deleted because serialising a
    /// 1080p frame a byte at a time measured 8.8 ms. This is 128 px across — 36
    /// KiB, a seventh of a scope trace — and it is asked for once, after a save.
    /// The size is what makes it a reading rather than a picture transport, and
    /// it is the caller's `max_edge` that keeps it one.
    ///
    /// Before this, the welcome screen photographed the Viewer widget, so a
    /// project saved with no Viewer on screen — a headless save, an After
    /// Effects conversion, a workspace with the panel closed — got no picture at
    /// all. This is the road that replaces it.
    ///
    /// Async rather than `#[frb(sync)]` deliberately: it renders, and a render
    /// on the interface thread is the interface stopped. The snapshot is taken
    /// under the read guard and the guard is dropped before the render begins
    /// (docs/14 §5) — a save must never wait behind a picture of itself.
    ///
    /// `None` on a machine with no graphics adapter, which is the same calm
    /// nothing every other render answers there; the row draws its placeholder.
    pub fn thumbnail(
        &self,
        frame: u64,
        max_edge: u32,
    ) -> Result<Option<BridgeRenderedFrame>, BridgeError> {
        let (document, longest) = {
            let proj = self.project()?;
            let proj = proj.read().map_err(|_| BridgeError::ReadFailed)?;
            let snapshot = proj.store.snapshot();
            let Some(lumit_core::model::ProjectItem::Composition(comp)) = snapshot.item(self.id)
            else {
                return Err(BridgeError::InvalidComp);
            };
            let longest = comp.width.max(comp.height).max(1);
            (snapshot, longest)
        };

        // Everything from here is outside the lock. The scale is what the
        // returned buffer is sized by, so `max_edge` is honoured exactly rather
        // than through the preview ladder the composite itself snaps to.
        let scale = (f64::from(max_edge.max(1)) / f64::from(longest)).clamp(1e-4, 1.0) as f32;
        let asked = crate::render::asked::Asked::by(self.project_id());
        let made = asked.during(|| crate::render::thumbnail(&document, self.id, frame, scale));
        Ok(made.map(|(rgba, width, height)| BridgeRenderedFrame {
            frame,
            width,
            height,
            rgba,
        }))
    }
}
