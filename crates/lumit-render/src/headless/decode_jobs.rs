use super::*;

impl HeadlessRenderer {
    /// The interactive render: composition `comp_id` at integer `frame`, read
    /// back to tightly-packed RGBA8 as `(pixels, width, height)`.
    ///
    /// This is the path a Viewer should drive. Unlike [`Self::render_rgba`] it:
    ///
    /// - **decodes at the preview resolution** `quality` asks for, so a source
    ///   shown in a small viewport is decoded small rather than in full and then
    ///   thrown away;
    /// - **reuses the pixels it already has** whenever the decode plan has not
    ///   changed. Dragging a transform or effect value alters what is done with
    ///   the footage, never which frame of it is wanted, so a drag composites
    ///   from the retained pixels and touches no file at all. That is what makes
    ///   a value drag feel live rather than stuttery.
    ///
    /// A Retime drag is the one live edit that *does* change the decode — it
    /// moves to a different source frame — so it cannot ride the retained
    /// pixels. It arrives as a patched document like any other provisional
    /// value, and the plan below re-reads the map from it. (A bespoke override
    /// parameter for this existed here, threaded through every caller and
    /// constructed by none of them; an earlier change removed it.)
    ///
    /// The document handed in may be a throwaway with a drag's provisional value
    /// already patched in; nothing is cached against its identity here, so that
    /// costs nothing. `scale` shrinks the returned buffer for the trip back to
    /// the frontend only (see [`resize_output`]).
    ///
    /// A missing layer is drawn as colour bars by the compositor itself, so the
    /// returned buffer already carries the slate.
    pub fn render_preview(
        &mut self,
        doc: &Arc<Document>,
        comp_id: Uuid,
        frame: u64,
        quality: Quality,
        scale: f32,
    ) -> Result<(Vec<u8>, u32, u32), String> {
        let (shown, cw, ch) = self.preview_display_texture(doc, comp_id, frame, quality)?;
        let Some(parts) = self.parts.as_ref() else {
            return Err("headless preview: renderer is unavailable after an earlier fault".into());
        };

        // The interactive path now composites at the preview scale (the
        // Realiser's `render_scale`), so on the Viewer path `shown` already IS
        // the size the frontend asked for and no second pass runs at all. The
        // resize below survives for the caller that composites full-size but
        // wants a smaller buffer back (export's letterbox path, `render_rgba`
        // with a scale) — reduced on the graphics card, before the read-back,
        // using the same `scaled_size` rounding the composite target used, so
        // the two can never disagree.
        let (sw, sh) = scaled_size(cw, ch, scale);
        if (sw, sh) == (shown.width(), shown.height()) {
            return parts
                .colour
                .readback8(&self.gpu, &shown)
                .map(|rgba| (rgba, sw, sh))
                .map_err(|e| format!("headless preview: {e}"));
        }
        // Neutral, and it must stay so: `shown` is already display-encoded, and
        // the Viewer's view was applied on the way there. Passing it again here
        // would expose the picture twice.
        let reduced = parts.colour.display_scaled(
            &self.gpu,
            &shown,
            sw,
            sh,
            lumit_gpu::DisplayParams::NEUTRAL,
        );
        parts
            .colour
            .readback8(&self.gpu, &reduced)
            .map(|rgba| (rgba, sw, sh))
            .map_err(|e| format!("headless preview: {e}"))
    }

    /// [`Self::render_preview`] at the comp's own size without waiting for
    /// the bytes: the frame is composited and its read-back started, and
    /// [`Self::finish_preview`] collects it. An export renders the next frame
    /// in between, so the copy off the card runs alongside it.
    pub fn start_preview(
        &mut self,
        doc: &Arc<Document>,
        comp_id: Uuid,
        frame: u64,
        quality: Quality,
    ) -> Result<lumit_gpu::PendingReadback, String> {
        self.start_preview_as(doc, comp_id, frame, quality, None)
            .map(|(pending, _)| pending)
    }

    pub fn start_preview_as(
        &mut self,
        doc: &Arc<Document>,
        comp_id: Uuid,
        frame: u64,
        quality: Quality,
        planes: Option<&lumit_gpu::yuv_pack::YuvWeights>,
    ) -> Result<(lumit_gpu::PendingReadback, bool), String> {
        let (shown, cw, ch) = self.preview_display_texture(doc, comp_id, frame, quality)?;
        let Some(parts) = self.parts.as_ref() else {
            return Err("headless preview: renderer is unavailable after an earlier fault".into());
        };
        let spare = self.spare_readback.take();
        let start = |picture: &wgpu::Texture| {
            let spare = match planes {
                Some(weights) => {
                    let started = parts
                        .colour
                        .start_yuv_readback(&self.gpu, picture, weights, spare);
                    match started {
                        Ok(pending) => return (pending, true),
                        Err(spare) => spare,
                    }
                }
                None => spare,
            };
            let pending = parts.colour.start_readback8_into(&self.gpu, picture, spare);
            (pending, false)
        };
        if (cw, ch) == (shown.width(), shown.height()) {
            return Ok(start(&shown));
        }
        // A coarse tier composited smaller: brought back up on the card, as
        // `render_preview` does at a scale of one.
        let full = parts.colour.display_scaled(
            &self.gpu,
            &shown,
            cw,
            ch,
            lumit_gpu::DisplayParams::NEUTRAL,
        );
        Ok(start(&full))
    }

    /// The bytes of a read-back [`Self::start_preview`] started, waiting for
    /// them. Its buffer is kept for the next one.
    pub fn finish_preview(
        &mut self,
        mut pending: lumit_gpu::PendingReadback,
    ) -> Result<Vec<u8>, String> {
        let bytes = pending
            .wait(&self.gpu)
            .map_err(|e| format!("headless preview: {e}"));
        self.spare_readback = pending.into_spare(&self.gpu);
        bytes
    }

    /// Fail a frame rather than stand the built-in engine in when a layer's
    /// model engine will not paint. Set on the renderer an export writes
    /// through: preview substitutes and says so on the row, and a file never
    /// carries the substitution (docs/08 §3.1, docs/impl/addons.md §6.3).
    pub fn refuse_substitution(&mut self) {
        self.pool.refuse_substitution();
        if let Some(parts) = &self.parts {
            parts.flow.borrow_mut().refuse_substitution();
        }
    }

    /// Hand frames decoded ahead to the render rather than copy them
    /// ([`crate::decode::DecodePool::hand_over_prefetched`]). Set on the
    /// renderer an export writes through.
    pub fn hand_over_prefetched(&mut self) {
        self.pool.hand_over_prefetched();
    }

    pub fn read_ahead_with(&mut self, ahead: &mut crate::prefetch::Prefetcher) {
        ahead.use_card(&self.gpu);
        self.pool.read_from(ahead.coming());
    }

    pub fn read_ahead(
        &mut self,
        ahead: &mut crate::prefetch::Prefetcher,
        wants: Vec<PrefetchWant>,
    ) {
        self.read_ahead_with(ahead);
        ahead.request_from(wants, |want| self.pool.lend(want));
    }

    pub fn keep_decoded(&mut self, item: Uuid, frame: usize, target_width: Option<u32>) {
        self.pool.keep(item, frame, target_width);
    }

    pub fn drop_attachments(&mut self) {
        if let Some(parts) = &self.parts {
            parts.compositor.drop_attachment();
            parts.colour.drop_pack_room();
        }
    }

    /// How many comp frames the interactive path has actually decoded. A live
    /// value drag must not move this — that is the whole promise of
    /// [`Self::render_preview`], and the preview tests assert it here.
    #[must_use]
    pub fn decoded_frames(&self) -> u64 {
        self.pool.comp_decodes()
    }

    /// The source decodes rendering `comp_id` at `frame` will perform — what a
    /// decode-ahead thread does early so the render itself is a cache hit
    /// (docs/impl/playback-scheduler.md §5, decode ∥ evaluate). Runs the same
    /// plan the render will run, so the two cannot want different frames.
    /// Slated (missing) media wants nothing — there is nothing to decode.
    pub fn prefetch_wants(
        &mut self,
        doc: &Arc<Document>,
        comp_id: Uuid,
        frame: u64,
        quality: Quality,
    ) -> Vec<PrefetchWant> {
        let Some(comp) = doc.comp(comp_id) else {
            return Vec::new();
        };
        let fps = comp.frame_rate.fps().max(1.0);
        let t = frame as f64 / fps;
        let jobs = plan_comp_frame_held(
            doc,
            comp,
            t,
            quality,
            &ProbeView {
                doc,
                probes: &self.probes,
            },
            None,
        );
        #[cfg(not(target_arch = "wasm32"))]
        let raw = self.video_layers(doc, comp, t, &jobs, quality, super::Present::Rgba8);
        #[cfg(target_arch = "wasm32")]
        let raw = std::collections::HashSet::<Uuid>::new();
        let mut wants = Vec::new();
        let mut seen = std::collections::HashSet::new();
        // A dissolve reads two files for one layer, so the clip under a job
        // is wanted beside it. That is also what keeps the outgoing clip's
        // stream open across the overlap, and what opens the incoming one
        // ahead of it ([`Self::cut_wants`]).
        for job in jobs
            .iter()
            .flat_map(|job| std::iter::once(job).chain(crate::overlap::under(job)))
        {
            if job.slate {
                continue;
            }
            let mut want = |frame: usize| {
                if !seen.insert((job.item, frame, job.target_width)) {
                    return;
                }
                wants.push(PrefetchWant {
                    item: job.item,
                    source: job.source.clone(),
                    frame,
                    target_width: job.target_width,
                    planes: raw
                        .contains(&job.layer)
                        .then_some((job.natural_w, job.natural_h)),
                });
            };
            want(job.source_frame);
            if let Some((ceil, _)) = job.blend {
                want(ceil);
            }
            for &(_, neighbour) in &job.temporal {
                want(neighbour);
            }
            for sample in &job.shutter {
                want(sample.source_frame);
                if let Some((ceil, _)) = sample.blend {
                    want(ceil);
                }
            }
        }
        wants
    }

    pub fn cut_wants(
        &mut self,
        doc: &Arc<Document>,
        comp_id: Uuid,
        after: u64,
        through: u64,
        quality: Quality,
    ) -> Vec<PrefetchWant> {
        let Some(comp) = doc.comp(comp_id) else {
            return Vec::new();
        };
        let fps = comp.frame_rate.fps().max(1.0);
        let further = through as f64 + fps.round();
        let mut starts: Vec<u64> = Vec::new();
        let mut coming: Vec<&FootageItem> = Vec::new();
        for layer in comp.layers.iter().filter(|l| !l.audio_only) {
            let LayerKind::Sequence { clips } = &layer.kind else {
                continue;
            };
            let offset = layer.start_offset.0.to_f64();
            for clip in clips {
                // The first comp frame at or after the clip's start. A leaf
                // float, as every frame the plan is asked about is.
                let first = ((clip.place_start.to_f64() + offset) * fps - 1e-6).ceil();
                if first > after as f64 && first <= through as f64 {
                    starts.push(first as u64);
                } else if first > through as f64 && first <= further {
                    let items = match clip.source {
                        lumit_core::sequence::ClipSource::Footage(item) => vec![item],
                        // A multicam clip opens its angle's files only.
                        lumit_core::sequence::ClipSource::Comp(nested) => {
                            lumit_core::multicam::angle_items(doc, clip).unwrap_or_else(|| {
                                doc.comp(nested).map_or_else(Vec::new, |c| {
                                    lumit_core::model::comp_footage_items(doc, c)
                                })
                            })
                        }
                        lumit_core::sequence::ClipSource::Solid(_) => Vec::new(),
                    };
                    for item in items {
                        if let Some(ProjectItem::Footage(f)) = doc.item(item) {
                            coming.push(f);
                        }
                    }
                }
            }
        }
        if let Ok(mut probes) = self.probes.try_borrow_mut() {
            self.probe_ahead
                .get_or_insert_with(ProbeAhead::start)
                .turn(&mut probes, &coming);
        }
        starts.sort_unstable();
        starts.dedup();
        let mut wants = Vec::new();
        for start in starts {
            let playing = self.prefetch_wants(doc, comp_id, start - 1, quality);
            for mut want in self.prefetch_wants(doc, comp_id, start, quality) {
                if playing.iter().any(|p| p.item == want.item) {
                    continue;
                }
                want.frame = want.frame.saturating_sub(1);
                wants.push(want);
            }
        }
        wants
    }

    #[must_use]
    pub fn holds_decoded(&self, item: Uuid, frame: usize, target_width: Option<u32>) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if self.pool.holds_planes(item, frame, target_width) {
            return true;
        }
        self.pool.holds(item, frame, target_width)
    }

    /// File one prefetched decode into the decoded-source cache, under exactly
    /// the key the render's own decode would use — so the render finds it and
    /// decodes nothing. The key is (item, source frame, decode width), and a
    /// frame read from a source the item no longer reads is let go.
    pub fn preload_decoded(&mut self, done: crate::prefetch::Prefetched) {
        self.pool.file(done);
    }

    #[must_use]
    pub fn decode_memory(&self) -> (usize, usize) {
        self.pool.memory()
    }

    #[must_use]
    pub fn gpu_allocator_bytes(&self) -> Option<(u64, u64)> {
        self.gpu.allocator_bytes()
    }

    #[must_use]
    pub fn unified_memory(&self) -> bool {
        self.gpu.unified_memory
    }

    #[must_use]
    pub fn gpu_live_objects(&self) -> (u64, u64) {
        self.gpu.live_objects()
    }

    /// Give the driver a turn to reclaim what has been dropped — see
    /// [`lumit_gpu::GpuContext::reclaim`]. Called once per worker turn.
    pub fn reclaim_gpu(&self) {
        self.gpu.reclaim();
    }

    #[must_use]
    pub fn software(&self) -> bool {
        self.gpu.software
    }

    /// Has the graphics device under this renderer been lost?
    ///
    /// Nothing here can be mended once it is true — every texture, pipeline and
    /// cached frame went with the device — so the only answer is to drop this
    /// renderer and build another. The render worker asks once a turn and does
    /// exactly that; see [`lumit_gpu::GpuContext::device_lost`].
    ///
    /// The first time it is true, every LFX effect in a frame of this
    /// renderer's that never finished takes a strike
    /// ([`crate::gpufx::lfx::strike_in_flight`]).
    #[must_use]
    pub fn device_lost(&self) -> bool {
        let lost = self.gpu.device_lost();
        if lost {
            crate::gpufx::lfx::strike_in_flight(&self.gpu);
        }
        lost
    }

    pub fn simulate_device_loss(&self) {
        self.gpu.simulate_device_loss();
    }

    /// Wait for the card to catch up and then reclaim — see
    /// [`lumit_gpu::GpuContext::settle`]. For measuring what is held at rest,
    /// and for an engine with nothing left to draw; never on a frame path.
    pub fn settle_gpu(&self) {
        self.gpu.settle();
    }

    pub fn set_decode_budget(&mut self, bytes: usize) {
        self.pool.set_budget(bytes);
    }

    /// Drop every cached decoded source frame and the retained pixels, keeping
    /// the open decoders (Settings → Clear cache).
    pub fn clear_decoded(&mut self) {
        self.pool.clear();
        self.retained = None;
    }
}
