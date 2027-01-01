use super::*;

impl WorkerEpochs {
    #[frb(ignore)]
    pub(super) fn begin_picture(
        &self,
        view: u32,
        active: u32,
        dragging: bool,
        playing: bool,
    ) -> crate::lanes::Turn {
        let (mut watch, mut at_once) = (Vec::new(), Vec::new());
        if playing {
            at_once.push(self.transport.token());
        }
        {
            let mut lanes = self.lanes.lock().unwrap_or_else(|e| e.into_inner());
            let lane = lanes.entry(view).or_default();
            watch.push(lane.epoch.token());
            if dragging {
                at_once.push(lane.settled.token());
            }
            if view == active {
                watch.push(lanes.entry(PREVIEW_LANE).or_default().epoch.token());
            }
        }
        crate::lanes::Lanes::begin(&self.stops, view, watch, at_once)
    }
}

/// Take everything queued, throw away what has been superseded, and serve the
/// rest.
#[frb(ignore)]
pub(super) fn handle_requests(
    request: WorkerRequest,
    receiver: &Receiver<WorkerRequest>,
    state: &mut WorkerState,
    stream: &mut WorkerResponseStream,
) {
    {
        // Latest wins — but *per kind*, which is the whole point.
        //
        // Anything that queued while the previous frame rendered is superseded:
        // a drag emits a request every ~20 ms and a render takes longer, so
        // without this the worker works through a backlog nothing will ever
        // see, each one delaying the only frame the user is waiting for
        // (docs/13 §2, B3: the *first* frame after an interaction is budgeted).
        //
        // What a picture supersedes is another picture. Draining to the single
        // newest request of any kind meant a Scopes trace threw away every
        // frame render queued behind it — and during playback the Scopes panel
        // asks every 120 ms while the Viewer asks every tick, so the picture
        // froze on its first frame while the scopes kept updating. A trace and
        // a frame are different jobs; neither is the other's replacement.
        let (pictures, scopes, sample, superseded) =
            drain_to_newest(request, receiver, classify_request, state.active_view());
        // Deliberately not logged. Superseding is the normal, healthy case —
        // it is how a drag stays attached to the pointer — and a line per
        // completed render is console I/O on the worker thread for something
        // that happens sixty times a second. `cache_stats` is where to look for
        // how the Viewer is actually doing.
        let _ = superseded;

        // Pictures first: they are what the user is looking at, and a trace of
        // a frame that is about to be replaced is worth less than the frame.
        //
        // A frame that cannot be rendered is dropped, not fatal: the worker has
        // to survive to serve the next request.
        for request in pictures.into_iter().chain(scopes).chain(sample) {
            let outcome = match request {
                // A newer picture for the same view stops this one part way.
                #[cfg(any(windows, target_os = "macos"))]
                WorkerRequest::ResolveFrame(request) => {
                    let result = resolve::frame(
                        state,
                        &request.composition,
                        request.seconds,
                        request.gpu,
                        request.end,
                    );
                    let _ = request.reply.send(result);
                    Ok(())
                }
                WorkerRequest::RenderComp(req) => {
                    let epochs = state.epochs.clone();
                    let turn = epochs.begin_picture(
                        req.view,
                        state.active_view(),
                        sharpen::dragged(),
                        state.playback.is_some(),
                    );
                    let out = render_comp(req, state, stream);
                    crate::lanes::Lanes::end(&epochs.stops, turn);
                    if let Some(playback) = &mut state.playback {
                        playback.catch_up();
                    }
                    out
                }
                WorkerRequest::SamplePixels(req) => sample_pixels(req, state, stream),
                // Named for what it does rather than "render", so the three
                // variants do not all share a prefix that says nothing.
                // While playing, a trace waits for the moment after a
                // picture has gone out, which is when the most time is free.
                // It reads a whole frame back off the card, 5 to 15 ms, and
                // served as it arrived that came out of the next picture.
                WorkerRequest::TraceScope(req) if state.playback.is_some() => {
                    state
                        .scope_waiting
                        .retain(|older| older.lane() != req.lane());
                    state.scope_waiting.push(req);
                    Ok(())
                }
                WorkerRequest::TraceScope(req) => trace_scope(req, state, stream),
                WorkerRequest::RenderCompWithPreview(req) => {
                    let _stop =
                        lumit_render::cancel::Scope::new(state.epochs.lane(PREVIEW_LANE).token());
                    render_comp_with_preview(req, state, stream)
                }
                WorkerRequest::RenderStaged(at) => staged::render(state, stream, at),
                WorkerRequest::RenderEditPreview(req) => {
                    let _stop =
                        lumit_render::cancel::Scope::new(state.epochs.lane(u32::MAX).token());
                    render_edit_preview(req, state, stream)
                }
                WorkerRequest::Play(req) => start_playback(req, state),
                WorkerRequest::StopPlayback => {
                    state.playback = None;
                    Ok(())
                }
                WorkerRequest::SetCameraView {
                    comp,
                    pose,
                    view,
                    draft,
                    ground,
                    canvas,
                    display,
                } => {
                    let matte = state.camera_views.get(&view).and_then(|v| v.matte);
                    let shown = pose.is_some() || display != Default::default() || matte.is_some();
                    let latch = shown.then(|| ViewLatch {
                        comp,
                        pose: pose.map(|p| p.core()),
                        draft,
                        canvas,
                        display,
                        matte,
                    });
                    let ground = ground.and_then(|colour| ground_of(state, comp, colour));
                    set_view(state, view, latch, ground);
                    Ok(())
                }
                WorkerRequest::SetMatteView { view, matte } => {
                    views::set_matte_view(state, view, matte);
                    Ok(())
                }
                WorkerRequest::RenderItem(req) => item::render_item(req, state, stream),
                WorkerRequest::CloseView(view) => {
                    close_view(state, view);
                    Ok(())
                }
                WorkerRequest::SetViewerLook {
                    stops,
                    tone_map,
                    transparent_background,
                    region,
                    colour_view,
                    view,
                } => {
                    // Kept as well as applied, so a renderer rebuilt after a
                    // device loss is looked *through* the same way.
                    state.looks.insert(
                        view,
                        ViewerLook {
                            stops,
                            tone_map,
                            transparent_background,
                            region,
                            colour_view,
                            ..Default::default()
                        },
                    );
                    let shown = state.playback.as_ref().map_or(view, |p| p.view);
                    look_at(state, shown);
                    // The look is folded into every frame's name
                    // (`named_under_view`), so this message renames every
                    // frame without moving the document revision — the one
                    // case the name memo's revision check cannot see. Left
                    // standing, the memo kept serving the old look's names:
                    // the cache bar read all-zero and the idle fill
                    // re-rendered frames it had already banked, for as long
                    // as the grid was up — which is its default state.
                    state.names.clear();
                    // And both readers of those names start over: the bar
                    // sweep rebuilds against the new names rather than
                    // refining a strip of the old ones, and the fill gets to
                    // find its window cold again.
                    state.published_bar = None;
                    state.fill_exhausted = false;
                    Ok(())
                }
            };
            if let Err(err) = outcome {
                note!("Dropping frame: {err}");
            }
        }
    }
}

/// How the drain treats each request kind.
///
/// A [`WorkerRequest::RenderComp`] is always newest-wins, WHATEVER its mode:
/// since playback moved into the worker the only RenderComp traffic
/// is "show me the frame under the playhead", and a playhead position the
/// user has already dragged past will never be looked at. Treating every-frame
/// scrubs as keep-all — a leftover from the deleted Dart-side playback
/// pipeline — made a playhead drag render every frame it crossed, in order,
/// long after the user had let go.
///
/// Transport commands are not pictures and must never be dropped: superseding
/// a Stop would leave playback running with nothing left to stop it. A display
/// view is not a picture either, and for the same reason: the last one
/// queued is the state the renderer must end up in, so dropping one because a
/// newer request of another kind arrived would leave the Viewer exposing frames
/// after the user had set it back to neutral.
#[frb(ignore)]
pub(super) fn classify_request(r: &WorkerRequest) -> DrainClass {
    match r {
        #[cfg(any(windows, target_os = "macos"))]
        WorkerRequest::ResolveFrame(_) => DrainClass::PictureKeepAll,
        WorkerRequest::TraceScope(req) => DrainClass::Scope(req.lane()),
        WorkerRequest::SamplePixels(_) => DrainClass::Sample,
        WorkerRequest::Play(_)
        | WorkerRequest::StopPlayback
        | WorkerRequest::SetCameraView { .. }
        | WorkerRequest::SetMatteView { .. }
        | WorkerRequest::CloseView(_)
        | WorkerRequest::SetViewerLook { .. } => DrainClass::PictureKeepAll,
        WorkerRequest::RenderComp(req) => DrainClass::PictureNewestWins(req.view),
        WorkerRequest::RenderItem(req) => DrainClass::PictureNewestWins(req.view),
        // A staged drag preview names no view of its own: it inherits
        // whichever view was latched, and a drag fronts the view it is in
        // before it stages anything (docs/impl/multi-viewer.md §2.1). So the
        // whole preview lane collapses together, as it always did.
        WorkerRequest::RenderStaged(_)
        | WorkerRequest::RenderCompWithPreview(_)
        | WorkerRequest::RenderEditPreview(_) => DrainClass::PictureNewestWins(PREVIEW_LANE),
    }
}

/// How the drain treats one queued request.
#[frb(ignore)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DrainClass {
    /// A stale one is worthless: only the newest survives (a scrub — the
    /// playhead position behind the newest will never be looked at).
    ///
    /// **Per view.** Collapsing every picture to one newest would starve every
    /// Viewer view but whichever asked last, so the newest survives *for each
    /// view* and the views keep their arrival order between them
    /// (docs/impl/multi-viewer.md §2.4 rule 2).
    PictureNewestWins(u32),
    /// Every one is served, in order (transport commands: Play and Stop; and
    /// the display view, which is a setting rather than a picture).
    PictureKeepAll,
    /// A trace; the newest of each lane survives, served after the pictures.
    Scope(u64),
    /// A dropper read; the newest survives, served after the pictures — and in
    /// its own lane, not the trace's. The two are different questions, and a
    /// Scopes panel open while the dropper is armed must not make either one
    /// throw the other away (the same reasoning that gave a trace its own lane
    /// against a frame).
    Sample,
}

/// The lane every drag preview shares, whichever view it is in.
pub(super) const PREVIEW_LANE: u32 = u32::MAX;

/// Take everything queued and keep what its class says to keep.
///
/// Generic over the classifier so the policy can be tested on its own — a
/// `WorkerRequest` needs a live project behind it, and the rule being tested has
/// nothing to do with rendering.
///
/// Returns `(pictures_in_order, scopes, sample, superseded_count)`.
#[frb(ignore)]
pub(super) fn drain_to_newest<T>(
    first: T,
    receiver: &Receiver<T>,
    classify: impl Fn(&T) -> DrainClass,
    priority: u32,
) -> (Vec<T>, Vec<T>, Option<T>, usize) {
    let mut kept: Vec<T> = Vec::new();
    // One survivor per view, in the order the views first asked.
    let mut newest_wins: Vec<(u32, T)> = Vec::new();
    // One trace per lane, in the order the lanes first asked.
    let mut scopes: Vec<(u64, T)> = Vec::new();
    let mut sample = None;
    let mut superseded = 0usize;
    let mut newest = Some(first);
    while let Some(item) = newest.take() {
        match classify(&item) {
            DrainClass::Scope(lane) => match scopes.iter_mut().find(|(l, _)| *l == lane) {
                Some(slot) => {
                    slot.1 = item;
                    superseded += 1;
                }
                None => scopes.push((lane, item)),
            },
            DrainClass::Sample => {
                if sample.replace(item).is_some() {
                    superseded += 1;
                }
            }
            DrainClass::PictureKeepAll => kept.push(item),
            DrainClass::PictureNewestWins(view) => {
                // A frame of the view being worked in, asked after a drag
                // preview, is the frame the drag ended on: the preview is
                // older than it, and run after it (the active view goes
                // first) it would leave the drag's last, reduced picture on
                // screen until the playhead moved.
                if view == priority && view != PREVIEW_LANE {
                    if let Some(at) = newest_wins.iter().position(|(v, _)| *v == PREVIEW_LANE) {
                        newest_wins.remove(at);
                        superseded += 1;
                    }
                }
                match newest_wins.iter_mut().find(|(v, _)| *v == view) {
                    Some(slot) => {
                        slot.1 = item;
                        superseded += 1;
                    }
                    None => newest_wins.push((view, item)),
                }
            }
        }
        newest = receiver.try_recv().ok();
    }
    // **The view being worked in goes first** (docs/impl/multi-viewer.md §2.4
    // rule 3). Renders are serial on this thread, so a background view's frame
    // ahead of the active one's is that whole render of added latency on the
    // picture the pointer is in. Stable, so the other views keep the order
    // they asked in. Only the pictures are re-ordered: the kept ones are
    // transport commands, and a Stop that ran after the render it was meant to
    // stop would leave playback going.
    newest_wins.sort_by_key(|(view, _)| *view != priority);
    // A surviving newest-wins picture runs after the kept ones: the kept ones
    // were asked for earlier, and order is part of every-frame's contract.
    kept.extend(newest_wins.into_iter().map(|(_, item)| item));
    let scopes = scopes.into_iter().map(|(_, item)| item).collect();
    (kept, scopes, sample, superseded)
}

pub(super) fn render_comp(
    req: RenderCompRequest,
    state: &mut WorkerState,
    stream: &mut WorkerResponseStream,
) -> Result<(), BridgeError> {
    #[cfg(any(windows, target_os = "macos"))]
    state.resolve_scales.insert(req.comp.id, req.play_scale);
    let (document, revision, can_undo) = {
        let document = state.project.state()?;
        let document = document.read().map_err(|_| BridgeError::ReadFailed)?;
        let (snapshot, revision) = document.store.snapshot_and_revision();
        (snapshot, revision, document.store.undo_takes_back(revision))
    };
    #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
    state.renderer.prepare_project_pipelines(&document);

    // Whose picture this is, from here until a request says otherwise
    // (docs/impl/multi-viewer.md §2.1), and looking the way that view looks.
    state.set_view_id(req.view);
    look_at(state, req.view);
    // Only the active view moves what the user is looking at: the fill's
    // anchor, and the chip, which only it carries. Another pane's render must
    // not pull either over to itself.
    let prefix = if req.active {
        state.last_shown = Some((req.view, req.comp.clone(), req.frame, req.scale));
        state.fill_at =
            (req.play_scale != req.scale).then(|| (req.comp.clone(), req.frame, req.play_scale));
        state.fill_exhausted = false;
        set_prefix(state, req.prefix.clone());
        state.prefix.clone()
    } else {
        state.beside_shown.retain(|shown| shown.0 != req.view);
        let shown = (req.view, req.comp.clone(), req.frame, req.scale);
        state.beside_shown.push(shown);
        None
    };
    // A run about to start shows this frame itself.
    let playing = req.active
        && state.playback.as_ref().is_some_and(|p| {
            p.last_presented.is_none()
                && p.ring.is_empty()
                && p.comp.id == req.comp.id
                && p.view == req.view
                && p.next == req.frame
                && p.scale == req.play_scale
                && p.revision == revision
        });
    let view = state.camera_view();
    let document = viewed_through(prefix, view, document);
    // A committed document: cacheable, and a held frame serves the scrub.
    // Not a 3D viewport's draft, which is never banked, so it never pushes
    // the Viewer's own frames out.
    let draft = view.is_some_and(|v| v.draft);
    let cacheable = crate::framecache::preview_enabled() && !draft;
    let before = over_budget::mark(state);
    let yields = state.renderer.frames_yielded();
    sharpen::forget(state, req.view);
    let size = sharpen::still_size(state, &req, &document, cacheable, draft, revision);
    let divisor = size.divisor;
    if playing && (!size.edited || divisor == 1) {
        return Ok(());
    }
    let shown_doc = if divisor > 1 {
        sharpen::drafted(&document)
    } else {
        document.clone()
    };
    if draft
        || size.edited
        || scrub::ready(
            state,
            stream,
            &req,
            &shown_doc,
            (size.scale, divisor),
            cacheable,
        )
    {
        let _draft = (divisor > 1).then(|| {
            lumit_render::plan::drag_preview(
                super::still_quality(size.scale / divisor as f32).display_scale,
            )
        });
        watched(state, stream, req.frame, size.measure, |state, stream| {
            publish_frame(
                state,
                req.comp.id,
                req.frame,
                size.scale / divisor as f32,
                &shown_doc,
                stream,
                req.mode,
                cacheable && divisor == 1,
            );
        });
    }
    scrub::finished();
    if playing {
        return Ok(());
    }
    if cacheable && req.active && divisor == 1 && !size.edited && !size.scrubbing {
        let quality = still_quality(req.play_scale);
        let last = document.comp(req.comp.id).map_or(0, |c| {
            c.frame_rate
                .frame_at(lumit_core::time::CompTime(c.duration.0))
                .max(1) as u64
                - 1
        });
        crate::name_ahead::name_ahead(
            &mut state.names,
            &state.renderer,
            &document,
            (revision, req.view, req.comp.id, crate::names::tag(quality)),
            quality,
            req.frame,
            last,
            1,
        );
    }
    let full = document.clone();
    sharpen::after_still(state, &req, size, (shown_doc, document), cacheable);
    if state.renderer.frames_yielded() != yields || over_budget::smaller(state, before).is_some() {
        sharpen::after_yield(state, &req, full, cacheable, before);
    }
    over_budget::tell(state, stream, before, revision, req.comp.id, can_undo);
    // A view drawn while another plays hands the renderer back to the run.
    if let Some(playing) = state.playback.as_ref().map(|p| p.view) {
        state.set_view_id(playing);
        look_at(state, playing);
    }
    Ok(())
}

/// Answer one dropper read: find the pixels, cut the window, publish it.
///
/// **A window, not a pixel.** The reply carries a whole square of the picture —
/// [`MAX_WINDOW`] a side — so the frontend can follow the pointer through it
/// without asking again. One read then serves a whole sweep of the pointer and
/// every change of sample size, instead of a request, a render lookup and a
/// stream message per mouse move. It stays a *reading* rather than a picture:
/// 129×129 is 66 KiB, a fraction of a millisecond in the codec, against 8 MiB
/// for a 1080p frame (the reason the read-back transport went).
///
/// The picture comes from the same places a trace's does, in the same order:
/// the frame **held on the card**, which on a zero-copy build is where the one
/// the Viewer is showing lives and the only place it lives; else the frame
/// banked in RAM — read **in place**, never cloned, since cutting a window out
/// of eight megabytes by copying all eight is the cost this is here to avoid —
/// else a render of it, banked so the next read of the same frame is free. The
/// dropper reads what is on screen, so taking it from the frame that IS on
/// screen is both the cheap answer and the true one. A **layer** read is the
/// one that can reuse neither: it
/// needs that layer alone, which is not what the composite shows, so it renders
/// the composition with the layer soloed and keeps the result in
/// `layer_sample`.
#[frb(ignore)]
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn sample_pixels(
    req: SamplePixelsRequest,
    state: &mut WorkerState,
    stream: &mut WorkerResponseStream,
) -> Result<(), BridgeError> {
    let (document, revision) = {
        let document = state.project.state()?;
        let document = document.read().map_err(|_| BridgeError::ReadFailed)?;
        document.store.snapshot_and_revision()
    };

    let layer_alone = req.layer.is_some();

    // The point arrives as a FRACTION of the picture, not as a pixel of
    // anything, and that is deliberate: the picture actually read may be a
    // reduced-resolution preview, so its pixel grid is not the composition's
    // and neither side can name a pixel in the other's. The reply says which
    // raster it cut from, and every pixel the caller then names is in that one.
    let (u, v) = (req.u.clamp(0.0, 1.0), req.v.clamp(0.0, 1.0));

    let cut = match &req.layer {
        Some(layer) => sample_layer_alone(&document, revision, layer.layer_id, &req, state)
            .and_then(|(w, h, rgba)| cut_patch(&rgba, w, h, u, v, req.window).map(|p| (p, w, h))),
        None => {
            // The picture this view shows, through its own 3D view, never
            // its matte view: a pick reads the picture itself.
            let view = state.camera_views.get(&req.view);
            let view = view.map(|v| ViewLatch { matte: None, ..*v });
            let document = viewed_through(None, view, document);
            // **The frame the Viewer is showing, wherever it is being kept.**
            // The dropper reads what is on screen, so the ladder is the same
            // one `trace_scope` walks, and in the same order — and naming the
            // frame here is what makes the rest of it honest. A banked frame
            // judged against a `None` name was thrown away as stale, and the
            // picture composited a second time for every window read.
            let quality = quality_for(req.scale);
            let name = state
                .renderer
                .frame_key(&document, req.comp.id, req.frame, quality);

            // The card first: on a zero-copy build the frame the Viewer shows
            // lives in VRAM and is banked in RAM nowhere at all, so the bank
            // below could never answer and every read of a few pixels cost a
            // whole composite. The window is cut out of the read-back before
            // any of it is put right, so this copies 129 pixels a side and not
            // the frame.
            let bgra = zero_copy_wants_bgra();
            let on_card = name.and_then(|key| {
                dropper::cut_from_card(&state.renderer, key, bgra, (u, v), req.window)
            });

            // Then the RAM bank, in place under the cache lock: a bounded copy
            // of the window's own pixels, not of the frame around them. A frame
            // that came down off the card is BGRA on two of the three
            // platforms, thus the window — and only the window — is put right
            // after the cut. Stale entries are passed over here for the same
            // reason as in `trace_scope`: a dropper reading the picture
            // frame 12 used to show is a wrong number, not a stale one.
            let still_current = |key: u128, quality: lumit_render::plan::Quality| {
                state
                    .renderer
                    .frame_key_presynced(&document, req.comp.id, req.frame, quality)
                    == Some(key)
            };
            let held = on_card.or_else(|| {
                crate::framecache::with_best_frame(
                    req.comp.id,
                    req.frame,
                    still_current,
                    |bytes, w, h, bgra| {
                        cut_patch(bytes, w, h, u, v, req.window).map(|mut p| {
                            if bgra {
                                for px in p.rgba.chunks_exact_mut(4) {
                                    px.swap(0, 2);
                                }
                            }
                            (p, w, h)
                        })
                    },
                )
                .flatten()
            });
            match held {
                Some(cut) => Some(cut),
                // Nothing held for this frame anywhere: render it once (banked
                // under the frame's content name, so a re-read of the same
                // frame is free) and cut from that.
                None => {
                    // A frame that cannot be named yet (its footage is still
                    // being probed, or a flare bake is being made) is rendered
                    // and not banked: an entry under a name the renderer did
                    // not keep is worse than no entry. A flare can also fall
                    // back to the previous lens *during* the render, which
                    // only the render can report — hence the count read
                    // either side of it.
                    let provenance = lumit_render::headless::FrameProvenance {
                        comp: req.comp.id,
                        frame: req.frame,
                        scale_q: lumit_render::headless::preview_scale_q(quality),
                        quality,
                    };
                    let made = match name.and_then(crate::framecache::get) {
                        Some(hit) => Some(hit),
                        None => {
                            let subs_before = state.renderer.flare_substitutions();
                            let made = state
                                .renderer
                                .render_preview(
                                    &document,
                                    req.comp.id,
                                    req.frame,
                                    quality,
                                    req.scale,
                                )
                                .ok()
                                .map(|(rgba, width, height)| (width, height, rgba));
                            if let (Some(key), Some((w, h, px))) = (name, made.as_ref()) {
                                if state.renderer.flare_substitutions() == subs_before {
                                    crate::framecache::put_rendered(key, provenance, *w, *h, px);
                                }
                            }
                            made
                        }
                    };
                    made.and_then(|(w, h, rgba)| {
                        cut_patch(&rgba, w, h, u, v, req.window).map(|p| (p, w, h))
                    })
                }
            }
        }
    };

    // Nothing to read: no reply is itself the answer — the magnifier keeps the
    // window it had until a new one arrives, rather than blanking.
    let Some((patch, width, height)) = cut else {
        return Ok(());
    };

    _ = stream.add(WorkerResponse::Sampled(
        crate::api::state::BridgeSampledPixels {
            window: patch.window,
            rgba: patch.rgba,
            width,
            height,
            x: patch.x,
            y: patch.y,
            frame: req.frame,
            view: req.view,
            layer_alone,
        },
    ));
    Ok(())
}
