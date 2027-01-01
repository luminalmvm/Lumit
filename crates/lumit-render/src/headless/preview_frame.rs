use super::*;
use crate::export::rate::Clock;

#[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
impl HeadlessRenderer {
    pub fn publish_vulkan(&mut self, prepared: &PreparedFrame, view: u32) -> Result<u64, String> {
        let staged = self.stage_vulkan(prepared, view)?;
        self.show_vulkan(staged, view)
    }

    pub fn stage_vulkan(
        &mut self,
        prepared: &PreparedFrame,
        view: u32,
    ) -> Result<crate::vulkan_viewer::StagedFrame, String> {
        let viewer = match self.vulkan_viewers.entry(view) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => {
                e.insert(crate::vulkan_viewer::Viewer::new(&self.gpu)?)
            }
        };
        viewer.stage(&self.gpu, &prepared.texture, &mut self.viewer_readers)
    }

    #[must_use]
    pub fn window_draws_it(&self) -> bool {
        lumit_gpu::desktop_device::window_draws(&self.gpu)
    }

    pub fn show_vulkan(
        &self,
        staged: crate::vulkan_viewer::StagedFrame,
        view: u32,
    ) -> Result<u64, String> {
        self.vulkan_viewers
            .get(&view)
            .ok_or_else(|| "Vulkan viewer no longer exists".to_string())?
            .show(staged)
    }
}

impl HeadlessRenderer {
    /// Let this renderer make a Lens flare's bake, and read a 3D model, beside
    /// the frame rather than inside it, so neither stops the picture.
    ///
    /// **Off by default, and the exporter never turns it on.** An export builds
    /// its own renderer on its own device, so it starts with an empty bake
    /// cache and bakes inside the frame exactly as it always did — which is
    /// what keeps the preview-equals-export identity true and an export
    /// bit-for-bit what it was. The Viewer's renderer turns it on.
    ///
    /// A frame drawn with the previous lens must not be filed under a name
    /// that says it was drawn with this one, so such a frame is made and not
    /// kept — see [`Self::flare_substitutions`], which says exactly which
    /// frames those were.
    pub fn set_deferred_flare_bakes(&self, deferred: bool) {
        crate::model::read_aside(deferred);
        if let Some(parts) = self.parts.as_ref() {
            parts.fx.set_deferred(deferred);
        }
    }

    pub fn set_exact_playback_render(&mut self, exact: bool) {
        self.set_deferred_flare_bakes(!exact);
        self.exact_playback_render = exact;
        if let Some(parts) = self.parts.as_ref() {
            parts.fx.set_light_in_turns(exact);
        }
    }

    pub(super) fn preview_display_texture_fmt(
        &mut self,
        doc: &Arc<Document>,
        comp_id: Uuid,
        frame: u64,
        quality: Quality,
        present: Present,
    ) -> Result<(wgpu::Texture, u32, u32), String> {
        self.let_go_if_starved();
        let mut drawn = self.draw_display_texture(doc, comp_id, frame, quality, present);
        while drawn.is_err() && self.slate_unread() {
            drawn = self.draw_display_texture(doc, comp_id, frame, quality, present);
        }
        if !self.let_go_if_starved() && drawn.is_ok() {
            if let Some(parts) = self.parts.as_ref() {
                parts.fx.drew_whole();
            }
        }
        drawn
    }

    fn draw_display_texture(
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
        let _foreground = lumit_gpu::pipeline_cache::foreground(&self.gpu.device);
        let _trace = self.gpu.trace_session();
        let planning = lumit_gpu::GpuContext::trace_cpu_phase("plan");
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
        let clock = self.clock;
        let t = Clock::moment(clock, comp, frame);

        let samples = if crate::plan::draft_scale().is_some() {
            1
        } else {
            self.gpu.sample_count(doc.anti_aliasing.samples_for(cw, ch))
        };
        let watcher = self.profiler_for(comp_id, frame);
        let _memo = lumit_eval::key_memo::KeyMemo::enter();
        self.probe_shown(doc, comp, t, quality);
        let probes = ProbeView {
            doc,
            probes: &self.probes,
        };
        let stores_pictures = !self.exact_playback_render
            && self
                .parts
                .as_ref()
                .is_some_and(|p| p.fx_cache.borrow().enabled());
        let keys = crate::cache::NestedKeys::new(
            doc,
            &probes,
            quality,
            stores_pictures,
            self.colour.frame_identity(),
        );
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
                parts.fx_cache.borrow_mut().unpin_nested((comp_id, frame));
                parts.flow.borrow_mut().next_frame((comp_id, frame));
            }
            let held: Option<crate::plan::HeldNested<'_>> =
                (stores_pictures && !self.measuring()).then_some(&held);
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
        let shapes = self.make_shapes(&shaders);
        if let Some(w) = &watcher {
            w.planned();
        }
        drop(planning);
        let decoding = lumit_gpu::GpuContext::trace_cpu_phase("decode");
        #[cfg(not(all(feature = "desktop-vulkan", any(windows, target_os = "linux"))))]
        let retained_eligible = true;
        #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
        let eligible = crate::vulkan_sources::eligible_jobs(&jobs);
        #[cfg(all(test, feature = "desktop-vulkan", any(windows, target_os = "linux")))]
        let eligible = if self.pool.probing_yuv() {
            Default::default()
        } else {
            eligible
        };
        #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
        let retained_eligible = self.retained.as_ref().is_none_or(|r| {
            r.pixels
                .layers
                .iter()
                .flat_map(|lp| std::iter::once(lp).chain(&lp.elsewhere))
                .all(|lp| {
                    lp.source.texture().is_none() || eligible.contains(&(lp.layer, lp.at.to_bits()))
                })
        });
        let reusable = matches!(
            &self.retained,
            Some(r) if r.comp == comp_id
                && retained_eligible
                && r.frame == frame
                && crate::plan::same_decode(&r.jobs, &jobs)
        );
        let total = jobs.len() as u32;
        if let Some(w) = watcher.as_ref().filter(|_| total > 0 && !reusable) {
            w.decoded(0, total);
        }
        #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
        let resident = if reusable {
            Vec::new()
        } else {
            let video_jobs = jobs
                .iter()
                .filter(|j| eligible.contains(&(j.layer, j.at.to_bits())));
            self.video_sources.reverse_plan(
                &self.gpu,
                frame,
                video_jobs.clone(),
                |id, at, cap| super::prepare_sources::reverse_span((comp, clock), id, at, cap),
                |at| {
                    let t = Clock::moment(clock, comp, at);
                    crate::plan::plan_comp_frame_held(doc, comp, t, quality, &probes, None)
                },
            );
            self.video_sources.pictures(&self.gpu, frame, video_jobs)
        };
        #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
        let ready: std::collections::HashSet<_> = resident
            .iter()
            .map(|lp| (lp.layer, lp.at.to_bits()))
            .collect();
        #[cfg(not(all(feature = "desktop-vulkan", any(windows, target_os = "linux"))))]
        let ready = std::collections::HashSet::<(Uuid, u64)>::new();
        if crate::cancel::requested() {
            return Err(crate::cancel::CANCELLED.into());
        }
        #[cfg(not(target_arch = "wasm32"))]
        let raw = if reusable || ready.len() == jobs.len() || self.measuring() {
            Default::default()
        } else {
            let mut raw = self.video_layers(doc, comp, t, &jobs, quality, present);
            raw.retain(|id| !ready.iter().any(|(layer, _)| layer == id));
            raw
        };
        drop(decoding);

        let Some(parts) = self.parts.take() else {
            return Err("headless preview: renderer is unavailable after an earlier fault".into());
        };
        // The project's colour depth, set on the context before anything is
        // built or drawn (docs/06 §3.4). Every texture in this frame reads it,
        // so it has to be settled before the first one exists — and the effect
        // engine for this depth is built here if this is the first frame to
        // want it.
        self.gpu.set_working_bits(doc.colour_depth.bits());
        let fx = parts.fx.for_gpu(&self.gpu);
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
            let decoding = lumit_gpu::GpuContext::trace_cpu_phase("decode");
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
            let mut reusable = reusable;
            let mut jobs = jobs;
            if let Some(sources) = sources {
                jobs.retain(|job| !sources.contains_key(&job.layer));
                reusable = !jobs.is_empty()
                    && ready.is_empty()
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
                    w.decoded(total, total);
                }
            } else if !reusable {
                let pending: Vec<_> = jobs
                    .iter()
                    .filter(|j| !ready.contains(&(j.layer, j.at.to_bits())))
                    .collect();
                let on_card = total - pending.len() as u32;
                let stood_in = lumit_media::stand_ins();
                probing::take_stills(self.stills_ahead.get_mut(), &mut self.pool, &pending);
                if sources.is_none() {
                    self.pool.begin_comp(&pending);
                }
                let told = |done: usize| {
                    if let Some(w) = &watcher {
                        w.decoded(on_card + done as u32, total);
                    }
                };
                let pixels = self
                    .pool
                    .decode_begun(comp_id, frame as usize, &pending, 0, &told)
                    .map_err(|e| crate::cancel::or_fault(e, "headless preview"));
                let pixels = match pixels {
                    Ok(pixels) => pixels,
                    Err(e) => break 'frame Err(e),
                };
                #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
                let pixels = CompFrame {
                    layers: crate::placed::fold(
                        pixels.layers.into_iter().chain(resident).collect(),
                    ),
                    ..pixels
                };
                if on_card > 0 && pending.is_empty() {
                    if let Some(w) = &watcher {
                        w.decoded(total, total);
                    }
                }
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
            drop(decoding);
            let building = lumit_gpu::GpuContext::trace_cpu_phase("build");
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
            let mut keys = keys;
            keys.served = Some(&served);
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
            #[cfg(target_arch = "wasm32")]
            let draws = build();
            for (name, raster) in &shapes.recv().unwrap_or_default() {
                crate::build::kept_raster::remember(*name, raster);
            }
            #[cfg(not(target_arch = "wasm32"))]
            crate::build::ready::draw_waiting(&draws, |name| {
                parts.flow.borrow_mut().holds_raster(name)
            });
            drop(building);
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
                w.prepare_clock(&self.gpu, &draws);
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
            let compositing = lumit_gpu::GpuContext::trace_cpu_phase("composite");
            parts.fx_cache.borrow_mut().share_nested(keys.take_uses());
            let linear = realiser.realise_region(
                Some(crate::track::camera_pose(doc, comp, t)),
                cw,
                ch,
                background,
                &draws,
                roi,
                self.ground,
            );
            parts.fx_cache.borrow_mut().finish_nested();
            #[cfg(not(target_arch = "wasm32"))]
            drop(video);
            drop(compositing);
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
            // A trail or cloud that stopped short is never shown. Any other
            // picture is whole, even when a newer one is waiting. Dropping it
            // left its work queued on the card under the next frame's.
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
            let _display = lumit_gpu::GpuContext::trace_cpu_phase("display");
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
        crate::build::kept_raster::let_go_of_large();
        // Only this composition's own graph: a graph placed in a layer comp
        // has walked too, and its outline is not this frame's.
        self.reach_seen = reach.get().filter(|_| comp.graph.is_some());
        // A frame that faulted is not published as a measurement: half a walk's
        // numbers would read as a comp that got cheaper.
        if out.is_ok() {
            if let Some(profile) =
                watcher.and_then(|w| w.finish(&self.gpu, self.measuring.unwrap_or_default()))
            {
                self.pending_profile = Some(profile);
            }
        }
        out.map(|shown| (shown, cw, ch))
    }

    fn make_shapes(
        &self,
        shaders: &crate::plan::PlannedShaders,
    ) -> std::sync::mpsc::Receiver<Vec<(u128, crate::draw::pixels::Raster)>> {
        use rayon::prelude::*;
        let mut arts = std::mem::take(&mut *shaders.shapes.borrow_mut());
        arts.sort_by_key(|a| a.name());
        arts.dedup_by_key(|a| a.name());
        if let Some(parts) = &self.parts {
            let mut flow = parts.flow.borrow_mut();
            arts.retain(|a| !flow.holds_raster(a.name()));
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
                    .map(crate::build::kept_raster::ShapeArt::keep)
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
    }

    pub fn measure_view(&mut self, view: Option<u32>) {
        self.measuring = view;
    }

    pub fn batched_frame_timings(&self) -> bool {
        crate::profile::clock::supported(&self.gpu)
    }

    pub fn poll_frame_profile(&mut self) -> bool {
        let Some(pending) = &mut self.pending_profile else {
            return false;
        };
        let Some(ok) = pending.poll(&self.gpu) else {
            return true;
        };
        if let (true, Some(ready), Some(sink)) =
            (ok, self.pending_profile.take(), self.profile.as_ref())
        {
            sink(ready.finish());
        }
        false
    }
}
