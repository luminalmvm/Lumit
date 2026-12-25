use super::*;

impl HeadlessRenderer {
    /// The content-hash name of this comp frame ([`crate::cache::frame_key`]),
    /// computed from **this renderer's own** probe results so the name and the
    /// pixels can never disagree about what a source file is. The Viewer's own
    /// way of looking is folded in ([`Self::named_under_view`]), so an exposed
    /// frame is named as one rather than left nameless.
    ///
    /// A file this frame shows is probed here if nothing has asked about it
    /// yet, exactly as a render would; a caller that then renders pays for the
    /// probe only once.
    pub fn frame_key(
        &mut self,
        doc: &Arc<Document>,
        comp_id: Uuid,
        frame: u64,
        quality: Quality,
    ) -> Option<u128> {
        // A flare bake in flight used to make this answer `None` —
        // for every comp, whether or not it held a flare. A keyframed
        // aperture keeps a bake in flight for as long as it plays, so that
        // rule stopped the whole project caching. The name is taken
        // here and the frame is *checked* afterwards instead: see
        // [`Self::flare_substitutions`], which counts the frames that
        // actually drew other optics than they name, and those alone are the
        // frames nobody banks.
        self.colour.sync(doc);
        self.frame_key_presynced(doc, comp_id, frame, quality)
    }

    /// [`Self::frame_key`] through `&self`, for a caller that holds the
    /// renderer shared while it names a run of frames. The name is from when
    /// every file a comp could show was probed ahead of such a run. Files are
    /// now probed as frames first need them, so there is nothing to do ahead
    /// and the two calls answer alike.
    #[must_use]
    pub fn frame_key_presynced(
        &self,
        doc: &Arc<Document>,
        comp_id: Uuid,
        frame: u64,
        quality: Quality,
    ) -> Option<u128> {
        let comp = doc.comp(comp_id)?;
        let _memo = lumit_eval::key_memo::KeyMemo::enter();
        self.probe_shown(
            doc,
            comp,
            frame as f64 / comp.frame_rate.fps().max(1.0),
            quality,
        );
        crate::cache::frame_key(
            doc,
            comp,
            frame as usize,
            quality,
            &ProbeView {
                doc,
                probes: &self.probes,
            },
        )
        .map(|k| self.named_under_view(k))
    }

    /// Composite one interactive frame and return the display-encoded GPU
    /// texture — the shared body of both interactive entry points. The texture
    /// is at the comp's dimensions times the preview scale (`quality`'s
    /// display scale under auto resolution — see [`composite_scale`]): the
    /// composite itself runs on the smaller raster, which is where a coarser
    /// preview actually gets cheaper. The returned pair is the LOGICAL comp
    /// dims; the texture's own `width()`/`height()` are the actual ones.
    ///
    /// Its callers differ only in what they do with the texture: read it back to
    /// bytes ([`Self::render_preview`]) or copy it into a texture the frontend
    /// samples directly ([`Self::render_to_shared`]). So both show the
    /// same pixels, and both get the drag fast path.
    pub(super) fn preview_display_texture(
        &mut self,
        doc: &Arc<Document>,
        comp_id: Uuid,
        frame: u64,
        quality: Quality,
    ) -> Result<(wgpu::Texture, u32, u32), String> {
        self.preview_display_texture_fmt(doc, comp_id, frame, quality, Present::Rgba8)
    }

    pub(super) fn preview_display_texture_fmt(
        &mut self,
        doc: &Arc<Document>,
        comp_id: Uuid,
        frame: u64,
        quality: Quality,
        present: Present,
    ) -> Result<(wgpu::Texture, u32, u32), String> {
        if crate::cancel::requested() {
            return Err(crate::cancel::CANCELLED.into());
        }
        let mut quality = quality;
        if crate::plan::draft_scale().is_some() {
            quality.draft = true;
        }
        let _shown = crate::plan::shown_at(composite_scale(quality));
        let yields = self.gpu.frames_yielded();
        let model_turns = crate::decode::model_turns();
        // The config the document names, before anything is drawn. Cheap when
        // nothing changed — one file read and a hash comparison — and the
        // reason a config edited on disk is picked up without anyone having to
        // remember to say so. The frontend calls [`Self::sync_colour`] on a
        // document change as well, so `frame_key` never names a frame under a
        // config the render is about to disagree with.
        self.colour.sync(doc);
        let comp = doc
            .comp(comp_id)
            .ok_or_else(|| "headless preview: unknown composition".to_string())?;
        let (cw, ch) = (comp.width, comp.height);
        let fps = comp.frame_rate.fps().max(1.0);
        let t = frame as f64 / fps;

        let samples = if crate::plan::draft_scale().is_some() {
            1
        } else {
            self.gpu.sample_count(doc.anti_aliasing.samples_for(cw, ch))
        };
        let watcher = self.profiler_for(comp_id, frame);
        let _memo = lumit_eval::key_memo::KeyMemo::enter();
        self.probe_shown(doc, comp, t, quality);
        // The nested-frame store: what the builder names each Precomp
        // by, and what the planner asks before decoding into one. Both use
        // the one keyer, so the name the plan found held is the name the
        // realiser asks for. A measured frame realises every Precomp so its
        // inner rows get numbers (see `Realiser::realise_nested`), so it must
        // not skip their decodes either.
        let probes = ProbeView {
            doc,
            probes: &self.probes,
        };
        let keys = crate::cache::NestedKeys::new(&probes, quality, self.colour.frame_identity());
        let shaders = crate::plan::PlannedShaders::default();
        let jobs = {
            let held = |read: &Arc<Document>,
                        nested: &Composition,
                        lt: f64,
                        inputs: Option<&lumit_core::model::EffectInstance>,
                        chain: &[f32]|
             -> bool {
                let Some(parts) = self.parts.as_ref() else {
                    return false;
                };
                // The name the builder gives that frame, a placed graph's Input values
                // included, or the planner skips decodes for a texture never found.
                let Some(key) =
                    crate::cache::NestedKeyer::nested_key_with(&keys, read, nested, lt, inputs)
                else {
                    return false;
                };
                let scale = chain.iter().fold(composite_scale(quality), |s, k| s * k);
                parts
                    .fx_cache
                    .borrow_mut()
                    .pin_nested(crate::fxops::nested_texture_key(key, scale, samples))
            };
            if let Some(parts) = self.parts.as_ref() {
                parts.fx_cache.borrow_mut().unpin_nested();
                parts.flow.borrow_mut().next_frame((comp_id, frame));
            }
            let held: Option<crate::plan::HeldNested<'_>> = if watcher
                .as_ref()
                .is_some_and(crate::profile::FrameProfiler::timing)
            {
                None
            } else {
                Some(&held)
            };
            crate::plan::planned(
                doc,
                Some(doc),
                comp,
                t,
                quality,
                &probes,
                held,
                (!cfg!(target_arch = "wasm32")).then_some(&shaders),
            )
        };
        if crate::cancel::requested() {
            return Err(crate::cancel::CANCELLED.into());
        }
        let jobs = if crate::nearest::active() {
            crate::nearest::stand_in(&self.pool, jobs)?
        } else {
            jobs
        };
        let shapes = {
            use rayon::prelude::*;
            let mut arts = std::mem::take(&mut *shaders.shapes.borrow_mut());
            arts.sort_by_key(|a| a.name());
            arts.dedup_by_key(|a| a.name());
            if let Some(parts) = &self.parts {
                let mut flow = parts.flow.borrow_mut();
                arts.retain(|a| a.name().is_some_and(|n| !flow.holds_raster(n)));
            }
            let mut room = crate::build::kept_raster::PLANNED_BYTES;
            arts.retain(|a| {
                let fits = a.cost() <= room;
                room -= if fits { a.cost() } else { 0 };
                fits
            });
            let (made, shapes) = std::sync::mpsc::channel();
            let make = move || {
                let kept = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    arts.par_iter()
                        .filter_map(crate::build::kept_raster::ShapeArt::keep)
                        .collect::<Vec<_>>()
                }));
                if let Ok(kept) = kept {
                    let _ = made.send(kept);
                }
            };
            #[cfg(not(target_arch = "wasm32"))]
            rayon::spawn(make);
            #[cfg(target_arch = "wasm32")]
            make();
            shapes
        };
        if let Some(w) = &watcher {
            w.planned();
        }
        let mut reusable = matches!(
            &self.retained,
            Some(r) if r.comp == comp_id
                && r.frame == frame
                && crate::plan::same_decode(&r.jobs, &jobs)
        );
        let planned = jobs.len() as u32;
        if let Some(w) = watcher.as_ref().filter(|_| planned > 0 && !reusable) {
            w.decoded(0, planned);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let raw = if !reusable && watcher.as_ref().is_none_or(|w| !w.timing()) {
            self.video_layers(doc, comp, t, &jobs, quality, present)
        } else {
            Default::default()
        };
        let Some(mut parts) = self.parts.take() else {
            return Err("headless preview: renderer is unavailable after an earlier fault".into());
        };
        // The project's colour depth, set on the context before anything is
        // built or drawn (docs/06 §3.4). Every texture in this frame reads it,
        // so it has to be settled before the first one exists — and the effect
        // engine for this depth is built here if this is the first frame to
        // want it.
        self.gpu.set_working_bits(doc.colour_depth.bits());
        parts.ensure_fx(&self.gpu);
        let Some(fx) = parts.fx.get(&self.gpu.working()) else {
            self.parts = Some(parts);
            crate::build::kept_raster::let_go_of_large();
            return Err("headless preview: no effect engine for the project's colour depth".into());
        };
        // The footage input transforms this comp asks for (docs/impl/ocio.md
        // §5.2). `None` — the usual case — is the built-in interpretation and
        // uploads nothing at all.
        let built =
            crate::colour::InputTransforms::build(doc, &self.colour, &self.gpu, &parts.colour);
        let inputs = (!built.is_empty()).then_some(built);
        let reach = std::cell::Cell::new(None);
        let out = 'frame: {
            let mut realiser = crate::realise::Realiser {
                graph_reach: Some(&reach),
                ctx: self.gpu.clone_handle(),
                engine: &parts.colour,
                compositor: &parts.compositor,
                fx,
                lut_cache: &parts.lut_cache,
                fx_cache: &parts.fx_cache,
                render_scale: composite_scale(quality),
                // The project's setting, resolved against what this adapter
                // will actually give. Preview and export both read the
                // same document field — unlike `render_scale`, which is a
                // preview-only reduction — so the two stay the same picture.
                samples,
                profiler: watcher.as_ref(),
                colour_inputs: inputs.as_ref(),
                colour_config: self.colour.loaded().filter(|l| l.usable()),
                flow: Some(&parts.flow),
                late_clones: None,
            };
            #[cfg(not(target_arch = "wasm32"))]
            let video = if raw.is_empty() {
                None
            } else {
                video::Batch::start(
                    &realiser.ctx,
                    &parts.compositor,
                    &mut self.pool,
                    (&jobs, &raw),
                    comp,
                    realiser.render_scale,
                    realiser.samples,
                )
            };
            #[cfg(not(target_arch = "wasm32"))]
            let sources = video.as_ref().map(|v| &v.sources).filter(|v| !v.is_empty());
            #[cfg(target_arch = "wasm32")]
            let sources: Option<&crate::build::walk::Sources> = None;
            if crate::cancel::requested() {
                break 'frame Err(crate::cancel::CANCELLED.to_string());
            }
            let mut stood_in_moved = false;
            let mut jobs = jobs;
            if let Some(sources) = sources {
                jobs.retain(|job| !sources.contains_key(&job.layer));
                reusable = !jobs.is_empty()
                    && matches!(
                        &self.retained,
                        Some(r) if r.comp == comp_id
                            && r.frame == frame
                            && crate::plan::same_decode(&r.jobs, &jobs)
                    );
            }
            if sources.is_some() && jobs.is_empty() {
                self.retained = None;
                if let Some(w) = &watcher {
                    w.decoded(planned, planned);
                }
            } else if !reusable {
                let total = jobs.len() as u32;
                let stood_in = lumit_media::stand_ins();
                probing::take_stills(self.stills_ahead.get_mut(), &mut self.pool, &jobs);
                let told = |done: usize| {
                    if let Some(w) = &watcher {
                        w.decoded(done as u32, total);
                    }
                };
                if sources.is_none() {
                    self.pool.begin_comp(&jobs);
                }
                let pixels = self
                    .pool
                    .decode_begun(comp_id, frame as usize, &jobs, 0, &told)
                    .map_err(|e| crate::cancel::or_fault(e, "headless preview"));
                let pixels = match pixels {
                    Ok(pixels) => pixels,
                    Err(e) => break 'frame Err(e),
                };
                if self.gpu.frames_yielded() != yields {
                    self.pool.forget_flow();
                    break 'frame Err(budget::YIELDED.into());
                }
                stood_in_moved = lumit_media::stand_ins() != stood_in;
                self.retained = Some(Retained {
                    comp: comp_id,
                    frame,
                    jobs: if stood_in_moved { Vec::new() } else { jobs },
                    pixels,
                });
            }
            let pixels_by_layer: HashMap<Uuid, &crate::decode::CompLayerPixels> = self
                .retained
                .iter()
                .flat_map(|r| &r.pixels.layers)
                .map(|lp| (lp.layer, lp))
                .collect();
            // Clone to points' pictures for a stream that is only made during
            // the render: the walk asks for them here once it has the stream.
            let late_clones = |spec: &crate::draw::LateClones, points: usize| {
                crate::build::late_clone_pictures(spec, points, &pixels_by_layer)
            };

            realiser.late_clones = Some(&late_clones);
            let top = realiser.render_scale;
            let fx_cache = &parts.fx_cache;
            let served = |key: u128, chain: &[(f32, f32)]| {
                let scale = chain
                    .iter()
                    .fold(top, |s, &(k, most)| if s > most { most * k } else { s * k });
                let key = crate::fxops::nested_texture_key(key, scale, samples);
                fx_cache.borrow().pinned(key)
            };
            let keys = crate::cache::NestedKeys {
                served: Some(&served),
                ..keys
            };
            let mut visited = vec![comp_id];
            if let Some(w) = &watcher {
                w.building();
            }
            let mut build = || {
                crate::build::walk::with_video(
                    doc,
                    comp,
                    t,
                    &pixels_by_layer,
                    &mut visited,
                    &keys,
                    sources,
                )
            };
            #[cfg(not(target_arch = "wasm32"))]
            let draws = fx.build_with_shaders(&self.gpu, shaders.get(), &mut build);
            let shapes = shapes.recv().unwrap_or_default();
            for (name, rgba) in &shapes {
                crate::build::kept_raster::remember(*name, rgba);
            }
            #[cfg(target_arch = "wasm32")]
            let draws = build();
            #[cfg(not(target_arch = "wasm32"))]
            crate::build::ready::draw_waiting(&draws, |name| {
                parts.flow.borrow_mut().holds_raster(name)
            });
            // Asked to stop during the walk: the list may be short a layer, so
            // it is never composited.
            if crate::cancel::requested() {
                break 'frame Err(crate::cancel::CANCELLED.to_string());
            }
            // The comp's backdrop is a way of viewing, not a layer;
            // with the transparency grid up the Viewer asks for none at all,
            // so what nothing covers arrives with zero alpha and the grid
            // shows through it.
            let background = if self.transparent_background {
                [0.0; 4]
            } else {
                comp.background.0.map(f64::from)
            };
            if let Some(w) = &watcher {
                w.compositing(draws.len() as u32);
            }
            // The region of interest: composite only the window the
            // Viewer asked for. `realise_region` refuses it — and composites
            // the whole frame — where an adjustment or a motion-blurring layer
            // stages through a comp-sized intermediate, so the picture is the
            // same either way and only the work differs. The crop below then
            // makes the returned texture the region's size regardless, so
            // everything downstream sees one shape.
            let roi = self.region_px(cw, ch);
            let short = realiser
                .frame_need(cw, ch, &draws)
                .saturating_sub(self.gpu.ledger().free(lumit_budget::Tier::Vram));
            if short > 0
                && self
                    .frame_textures
                    .shed(usize::try_from(short).unwrap_or(usize::MAX))
                    > 0
            {
                self.frame_texture_version += 1;
            }
            let _ = crate::cancel::drawn_short();
            let over_before = (self.gpu.frames_over_budget(), self.gpu.frames_undrawable());
            let linear = realiser.realise_region(
                Some(crate::track::camera_pose(doc, comp, t)),
                cw,
                ch,
                background,
                &draws,
                roi,
                self.ground,
            );
            #[cfg(not(target_arch = "wasm32"))]
            drop(video);
            if stood_in_moved {
                parts.flow.borrow_mut().let_go_of_pictures();
            }
            if crate::decode::model_turns() != model_turns {
                parts.fx_cache.borrow_mut().clear();
            }
            if let Some(why) = self.skipped_over_budget(over_before) {
                break 'frame Err(why);
            }
            if self.gpu.frames_yielded() != yields {
                break 'frame Err(budget::YIELDED.into());
            }
            // A trail that stopped short is never shown. Any other picture is
            // whole, even when a newer one is waiting. Dropping it left its
            // work queued on the card under the next frame's.
            if crate::cancel::drawn_short() {
                break 'frame Err(crate::cancel::CANCELLED.to_string());
            }
            if let Some(why) = parts.flow.borrow_mut().take_refusal() {
                break 'frame Err(why);
            }
            let linear = match roi {
                Some(r)
                    if (linear.width(), linear.height())
                        != r.target_size(realiser.render_scale) =>
                {
                    crop::crop_texture(&self.gpu, &linear, r, realiser.render_scale, (cw, ch))
                }
                _ => linear,
            };
            if let Some(w) = &watcher {
                w.presenting();
            }
            // The one place the Viewer's own way of looking is applied: on the
            // linear composite, on its way to display bytes (docs/06 §3.3).
            // The baked display transform, if there is one. Uploaded here and
            // dropped with the frame: one table per pass is nothing beside the
            // composite that just ran, and holding it would mean holding a
            // graphics-card resource keyed on a state that changes with a
            // menu tick.
            let artefact = self
                .display_tables()
                .map(|t| parts.colour.upload_ocio(&self.gpu, &t));
            let artefact = artefact.as_ref();
            Ok(match present {
                Present::Bgra8 => parts
                    .colour
                    .display_bgra_through(&self.gpu, &linear, self.view, artefact),
                Present::Rgba8 => parts
                    .colour
                    .display_through(&self.gpu, &linear, self.view, artefact),
                // The deep pass resamples on its way out where the eight-bit
                // caller would have resampled afterwards (`render_preview`'s
                // `display_scaled`), so a coarse tier still delivers the comp's
                // own raster and only one pass ever touches these pixels.
                Present::Rgba16 => {
                    let size = ((linear.width(), linear.height()) != (cw, ch)).then_some((cw, ch));
                    parts
                        .colour
                        .display16_through(&self.gpu, &linear, size, self.view, artefact)
                }
                // Handed over as it is. A coarse preview tier would be the
                // wrong size, but export always composites at 1.0, so there is
                // nothing to resample and nothing to run.
                Present::LinearF32 => linear,
            })
        };
        // Return the engines to the pool even on error, so one failed frame does
        // not discard the compiled shaders.
        self.parts = Some(parts);
        // Only this composition's own graph: a graph placed in a layer comp
        // has walked too, and its outline is not this frame's.
        self.reach_seen = reach.get().filter(|_| comp.graph.is_some());
        // A frame that faulted is not published as a measurement: half a walk's
        // numbers would read as a comp that got cheaper.
        if out.is_ok() {
            if let (Some(profile), Some(sink)) =
                (watcher.and_then(|w| w.finish()), self.profile.as_ref())
            {
                sink(profile);
            }
        }
        out.map(|shown| (shown, cw, ch))
    }
}
