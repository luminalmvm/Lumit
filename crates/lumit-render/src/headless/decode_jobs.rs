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
        let reduced;
        let image = if (sw, sh) == (shown.width(), shown.height()) {
            &shown
        } else {
            reduced = parts.colour.display_scaled(
                &self.gpu,
                &shown,
                sw,
                sh,
                lumit_gpu::DisplayParams::NEUTRAL,
            );
            &reduced
        };
        let pixels = parts.colour.readback8(&self.gpu, image);
        self.poll_frame_profile();
        pixels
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
            .map(|p| p.0)
    }

    pub(crate) fn start_preview_as(
        &mut self,
        doc: &Arc<Document>,
        comp_id: Uuid,
        frame: u64,
        quality: Quality,
        weights: Option<&lumit_gpu::yuv_pack::YuvWeights>,
    ) -> Result<(lumit_gpu::PendingReadback, bool), String> {
        let full = self.export_texture(doc, comp_id, frame, quality)?;
        let parts = self.parts.as_ref().ok_or("headless preview: no renderer")?;
        let spare = self.spare_readback.take();
        let spare = if let Some(weights) = weights {
            match parts
                .colour
                .start_yuv_readback(&self.gpu, &full, weights, spare)
            {
                Ok(pending) => return Ok((pending, true)),
                Err(spare) => spare,
            }
        } else {
            spare
        };
        Ok((
            parts.colour.start_readback8_into(&self.gpu, &full, spare),
            false,
        ))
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

    pub fn keep_decoded(&mut self, item: Uuid, frame: usize, target_width: Option<u32>) {
        self.pool.keep(item, frame, target_width);
    }

    /// How many comp frames the interactive path has actually decoded. A live
    /// value drag must not move this — that is the whole promise of
    /// [`Self::render_preview`], and the preview tests assert it here.
    #[must_use]
    pub fn decoded_frames(&self) -> u64 {
        self.pool.comp_decodes()
    }

    #[must_use]
    pub fn holds_decoded(&self, item: Uuid, frame: usize, target_width: Option<u32>) -> bool {
        self.pool.holds(item, frame, target_width)
    }

    /// File one prefetched decode into the decoded-source cache, under exactly
    /// the key the render's own decode would use — so the render finds it and
    /// decodes nothing. The key is (item, source frame, decode width), and a
    /// frame read from a source the item no longer reads is let go.
    pub fn preload_decoded(&mut self, done: crate::prefetch::Prefetched) {
        self.pool.preload(
            done.item,
            &done.source,
            done.frame,
            done.target_width,
            done.decoded,
        );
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
        #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
        self.video_sources.clear_textures();
        self.pool.clear();
        self.retained = None;
    }
}
