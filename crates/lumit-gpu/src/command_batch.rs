use super::*;

const UNSENT_SHARE: u64 = 16;
const UNSENT_FLOOR: u64 = 256 << 20;
const SENT_AFTER_AN_EFFECT: u64 = 128 << 20;

impl std::ops::Deref for EncoderGuard<'_> {
    type Target = wgpu::CommandEncoder;
    fn deref(&self) -> &Self::Target {
        // One of the two is always set, and the batched slot is always filled.
        // `expect` is unreachable rather than a judgement call, and an engine
        // crate may not panic (docs/14-ENGINEERING-RULES.md §4) — but there is
        // no `&CommandEncoder` to return instead, and returning a wrong one
        // would corrupt a frame silently. The invariant is upheld two functions
        // away, in `encoder`, and nothing else can construct this type.
        match (&self.owned, &self.batched) {
            (Some(enc), _) => enc,
            (None, Some(slot)) => slot.as_ref().unwrap_or_else(|| unreachable!()),
            (None, None) => unreachable!(),
        }
    }
}

impl std::ops::DerefMut for EncoderGuard<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        match (&mut self.owned, &mut self.batched) {
            (Some(enc), _) => enc,
            (None, Some(slot)) => slot.as_mut().unwrap_or_else(|| unreachable!()),
            (None, None) => unreachable!(),
        }
    }
}

impl Drop for EncoderGuard<'_> {
    fn drop(&mut self) {
        // Only an owned encoder is submitted here. A batched one belongs to the
        // frame and is submitted once, by `end_frame`.
        if let Some(enc) = self.owned.take() {
            self.ctx.submit([enc.finish()]);
        }
        if self.batched.take().is_some()
            && PASSES_HELD_SO_METAL_REUSES_TEXTURES
                .is_some_and(|most| self.ctx.passes_held.get() >= most)
        {
            self.ctx.flush();
        }
    }
}

const PASSES_HELD_SO_METAL_REUSES_TEXTURES: Option<u32> = if cfg!(target_os = "macos") {
    Some(20)
} else {
    None
};

impl GpuContext {
    /// Hand one command buffer to the driver, counting it (see
    /// [`Self::submits_so_far`]). Every submission in the engine comes through
    /// here.
    pub fn submit(
        &self,
        buffers: impl IntoIterator<Item = wgpu::CommandBuffer>,
    ) -> wgpu::SubmissionIndex {
        let mut n = 0u64;
        self.unmap_staging();
        self.send_lent();
        self.unsent.set(0);
        let index = self.queue.submit(buffers.into_iter().inspect(|_| n += 1));
        self.return_staging();
        self.return_lent();
        *self.last_submission.borrow_mut() = Some(index.clone());
        self.keep_within(&self.submitted, index.clone(), pacing::submits_in_flight());
        self.submits
            .fetch_add(n, std::sync::atomic::Ordering::Relaxed);
        let noted = std::mem::take(&mut *self.noted.borrow_mut());
        if !noted.is_empty() {
            if let Ok(mut flight) = self.in_flight.lock() {
                for tag in noted {
                    if !flight.contains(&tag) {
                        flight.push(tag);
                    }
                }
            }
        }
        index
    }

    /// How many command buffers this context has submitted so far. Take it
    /// either side of a render and the difference is that render's submissions
    /// — nobody else's (see [`Self::submits`]).
    #[must_use]
    pub fn submits_so_far(&self) -> u64 {
        self.submits.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// What the graphics driver is holding for this device: bytes live in
    /// allocations, and bytes reserved in the blocks they were carved from.
    ///
    /// `None` where the backend keeps no such accounting — which is **every
    /// Mac**: the allocator report is Vulkan and D3D12 only, and Metal does its
    /// own allocation. Read [`Self::live_objects`] and [`Self::device_bytes`]
    /// there, which is why both exist.
    #[must_use]
    pub fn allocator_bytes(&self) -> Option<(u64, u64)> {
        let report = self
            .device
            .generate_allocator_report()
            .map(|r| (r.total_allocated_bytes, r.total_reserved_bytes));
        #[cfg(all(windows, feature = "shared-texture"))]
        let report = report.or_else(|| shared::vulkan::card_usage(self).map(|used| (used, used)));
        report
    }

    /// How many textures and buffers the driver is holding for this device
    /// right now — `(textures, buffers)`.
    ///
    /// Every backend keeps these, Metal included.
    #[must_use]
    pub fn live_objects(&self) -> (u64, u64) {
        let counters = self.device.get_internal_counters();
        (
            counters.hal.textures.read() as u64,
            counters.hal.buffers.read() as u64,
        )
    }

    /// Give the driver a turn to hand back what the engine has dropped.
    ///
    /// Dropping a texture or a buffer does not free it: wgpu marks it destroyed
    /// and reclaims it on the device's next *maintain*. A renderer that draws
    /// to a window gets maintains for free from presenting; this engine renders
    /// into caches, on a worker thread, and idles.
    ///
    /// Non-blocking: this drains what has already finished and returns. It is
    /// cheap enough to call on every turn of the worker's loop.
    pub fn reclaim(&self) {
        if self.device_lost() {
            return;
        }
        let done = self.device.poll(wgpu::Maintain::Poll);
        self.forget_finished(done);
        self.let_go_of_staging();
        if self.pool.expire_idle() {
            #[cfg(windows)]
            #[allow(unsafe_code)]
            // SAFETY: The HAL reference stays inside the callback and only releases unoccupied blocks.
            unsafe {
                self.device
                    .as_hal::<wgpu::hal::api::Vulkan, _, _>(|device| {
                        if let Some(device) = device {
                            device.trim_unused_memory();
                        }
                    });
            }
        }
        self.save_pipeline_cache();
    }

    /// Note that work tagged `tag` was recorded on this handle, for
    /// [`Self::take_in_flight`] to blame if the device is lost before it
    /// finishes. It counts from this handle's next submit.
    pub fn note_in_flight(&self, tag: u64) {
        let mut noted = self.noted.borrow_mut();
        if !noted.contains(&tag) {
            noted.push(tag);
        }
    }

    pub fn take_in_flight(&self) -> Vec<u64> {
        self.in_flight
            .lock()
            .map(|mut noted| std::mem::take(&mut *noted))
            .unwrap_or_default()
    }

    /// An empty queue on a live device means everything noted finished.
    pub(super) fn forget_finished(&self, done: wgpu::MaintainResult) {
        #[cfg(target_os = "macos")]
        self.notice_refused_work();
        if done.is_queue_empty() && !self.device_lost() {
            if let Ok(mut noted) = self.in_flight.lock() {
                noted.clear();
            }
        }
    }

    /// Lose the device once Metal has given up on some of its work: wgpu calls
    /// work finished whether or not it succeeded, and nothing after it runs.
    #[cfg(target_os = "macos")]
    #[allow(unsafe_code)]
    fn notice_refused_work(&self) {
        if self.device_lost() {
            return;
        }
        // SAFETY: the HAL reference stays inside the callback.
        let why = unsafe {
            self.device.as_hal::<wgpu::hal::api::Metal, _, _>(|device| {
                device.and_then(|device| device.refused().get().cloned())
            })
        };
        if let Some(why) = why {
            crate::diagnose(&format!("lumit-gpu: Metal gave up on some work: {why}"));
            self.queue.submit([]);
        }
    }

    /// Wait for the card to finish what it has been given, *then* reclaim —
    /// the blocking sibling of [`Self::reclaim`].
    ///
    /// This one waits for the queue to empty first, so what is still held
    /// afterwards is what is *genuinely* still held. Two callers want that: a
    /// measurement of memory at rest, which is otherwise measuring how far
    /// ahead of the card the CPU happened to be; and an engine going idle,
    /// where there is by definition no frame to stall.
    ///
    /// **Never on a frame path.** It blocks until the card is done.
    pub fn settle(&self) {
        if self.device_lost() {
            return;
        }
        let done = self.device.poll(wgpu::Maintain::Wait);
        self.forget_finished(done);
    }

    /// Start batching: from here until the matching [`Self::end_frame`], every
    /// [`Self::encoder`] records into one command buffer and nothing is
    /// submitted.
    ///
    /// Nests. Only the outermost pair actually opens and closes the batch.
    pub fn begin_frame(&self) {
        if self.frame_depth.get() == 0 {
            if !self.pool.nested {
                self.note_frame_start();
            }
            self.ledger.begin_drawing();
        }
        self.frame_depth.set(self.frame_depth.get() + 1);
    }

    /// Let go of everything the frame was holding: the work-texture pool, and
    /// the ledger charge that accounts for it.
    ///
    /// **The two must always go together.** The charge is what the ledger
    /// believes about the pool, so what the pool keeps keeps that much of the
    /// charge and the rest ends here.
    ///
    /// What is dropped here the driver hands back on the next `reclaim`.
    pub(super) fn release_frame_memory(&self) {
        let charge = self.frame_charge.borrow_mut().take();
        self.pool.close_frame(charge, self);
        // Latched before it is cleared: the live figure belongs to the next
        // frame's grant, the latched one to whoever asks after this one.
        self.last_overdrawn.set(self.overdrawn.get());
        self.overdrawn.set(0);
    }

    /// What this renderer is holding, and what it may still hold (docs/13 §3).
    ///
    /// Shared across every context that came from one device, because they are
    /// all spending one card's memory.
    #[must_use]
    pub fn ledger(&self) -> &std::sync::Arc<lumit_budget::Ledger> {
        &self.ledger
    }

    /// How close the card is to its ceiling right now.
    ///
    /// The signal a kernel reads to trim its own work before it is refused, and
    /// the one the effect walk reads to stop adding passes (docs/13 §4).
    #[must_use]
    pub fn vram_pressure(&self) -> lumit_budget::Pressure {
        self.ledger.pressure(lumit_budget::Tier::Vram)
    }

    /// Open a frame, refusing it outright if `estimate` bytes of video memory
    /// cannot be reserved for it.
    ///
    /// A texture cannot be refused half way through a pass — the pass would draw
    /// nothing rather than something smaller — so the decision is made once,
    /// before any of it starts.
    ///
    /// `estimate` is the frame's expected **peak**, not its total: the work
    /// texture pool hands the same memory round.
    ///
    /// Only the outermost frame reserves. A nested comp or a shutter sample
    /// opens a frame inside this one and is already covered by it.
    ///
    /// # Errors
    ///
    /// [`lumit_budget::BudgetError::Denied`], naming what was wanted and what
    /// was free.
    pub fn try_begin_frame(&self, estimate: u64) -> Result<(), lumit_budget::BudgetError> {
        if !self.in_frame() && !self.pool.nested {
            self.note_frame_asked(estimate);
            self.pool.reserve_frame(&self.ledger, estimate)?;
            self.overdrawn.set(0);
        }
        self.begin_frame();
        Ok(())
    }

    pub(super) fn hold_vram(&self, more: lumit_budget::Reservation) {
        let mut charge = self.frame_charge.borrow_mut();
        match charge.as_mut() {
            // A same-tier fold always succeeds, and both are Vram.
            Some(held) => {
                let _ = held.absorb(more);
            }
            None => *charge = Some(more),
        }
    }

    /// Charge the ledger for a texture this frame has just made.
    ///
    /// Folded into the frame's one reservation rather than held per texture,
    /// because a work texture's life *is* the frame.
    ///
    /// **It cannot refuse**: the caller has no way to carry on without the
    /// texture. What it does instead is record the overdraft. The place that
    /// can say no is [`Self::try_begin_frame`].
    pub(crate) fn charge_vram(&self, bytes: u64) {
        self.unsent.set(self.unsent.get().saturating_add(bytes));
        let mut bytes = bytes;
        if let Some(paid) = self.pool.claim(bytes) {
            bytes -= paid.bytes();
            self.hold_vram(paid);
            if bytes == 0 {
                return;
            }
        }
        match self.pool.reserve(&self.ledger, bytes) {
            Ok(more) => self.hold_vram(more),
            Err(_) => self
                .overdrawn
                .set(self.overdrawn.get().saturating_add(bytes)),
        }
    }

    /// Let go of `bytes` of this frame's charge, because something that
    /// outlives the frame has taken the texture and reserved for it itself.
    ///
    /// Without this the bytes would be counted twice until the frame ended, and
    /// a card that had room would be told it was full.
    ///
    /// An overdraft is settled first, because those bytes were never granted —
    /// giving them back would credit the ledger for memory it never lent.
    pub fn hand_off_vram(&self, bytes: u64) {
        let over = self.overdrawn.get();
        let settled = over.min(bytes);
        self.overdrawn.set(over - settled);
        let Some(rest) = bytes.checked_sub(settled).filter(|b| *b > 0) else {
            return;
        };
        if let Some(held) = self.frame_charge.borrow_mut().as_mut() {
            let keeping = held.bytes().saturating_sub(rest);
            held.shrink_to(keeping);
        }
    }

    /// Bytes this frame asked the ledger for and did not get.
    ///
    /// Nought on every ordinary frame. Anything else means the frame outgrew
    /// what was reserved for it.
    #[must_use]
    pub fn vram_overdrawn(&self) -> u64 {
        self.overdrawn.get()
    }

    /// Bytes the **last closed** frame asked the card for and did not get.
    ///
    /// [`Self::vram_overdrawn`] is the live count and is zeroed when a frame
    /// closes, so read from outside a frame it is always nought.
    #[must_use]
    pub fn last_frame_overdrawn(&self) -> u64 {
        self.last_overdrawn.get()
    }

    /// Close one [`Self::begin_frame`]. On the outermost one, submit whatever
    /// the batch holds and empty the work-texture pool.
    ///
    /// **And wait for the card when it has fallen behind.** A texture the frame
    /// dropped cannot be freed until the card has run the commands that use it.
    /// So no more than [`FRAMES_IN_FLIGHT`] frames are left with the card:
    /// closing one more waits for the oldest. A card that keeps up never waits
    /// here.
    pub fn end_frame(&self) {
        let depth = self.frame_depth.get().saturating_sub(1);
        self.frame_depth.set(depth);
        if depth == 0 {
            self.flush();
            if !self.pool.nested {
                self.note_frame_end();
            }
            self.release_frame_memory();
            self.ledger.end_drawing();
            // The frame's last submission comes after every batch it paced.
            if let Ok(mut batches) = self.batches_in_flight.lock() {
                batches.clear();
            }
            self.wait_for_frames_behind();
        }
    }

    pub fn in_one_go<R>(&self, record: impl FnOnce() -> R) -> R {
        self.frame_depth.set(self.frame_depth.get() + 1);
        let made = record();
        let depth = self.frame_depth.get().saturating_sub(1);
        self.frame_depth.set(depth);
        if depth == 0 {
            self.flush();
        }
        made
    }

    pub(super) fn wait_for_frames_behind(&self) {
        let closed = self.last_submission.borrow_mut().take();
        if let Some(closed) = closed {
            self.keep_within(&self.frames_in_flight, closed, FRAMES_IN_FLIGHT);
        }
    }

    #[must_use]
    pub fn frames_in_flight(&self) -> usize {
        self.frames_in_flight
            .lock()
            .map_or(0, |frames| frames.len())
    }

    #[must_use]
    pub fn hand_over(&self) -> Option<wgpu::SubmissionIndex> {
        cfg!(target_os = "macos").then(|| {
            self.flush();
            self.queue.submit([])
        })
    }

    /// Offer a work texture back to the frame's pool, for a later pass in the
    /// same frame to write into (see [`Self::pool`]).
    ///
    /// The caller promises that nothing recorded from here on reads it. Outside
    /// a frame batch this does nothing, which is what keeps the pool inside the
    /// one command buffer whose order makes it safe.
    ///
    /// The next pass to take the texture gets it blank, unless it fills it.
    pub fn recycle(&self, tex: wgpu::Texture) {
        if self.frame_depth.get() == 0
            || tex.usage() != WORK_USAGE
            || tex.dimension() != wgpu::TextureDimension::D2
            || tex.sample_count() != 1
            || tex.mip_level_count() != 1
            || tex.depth_or_array_layers() != 1
        {
            return;
        }
        self.pool.put(tex);
    }

    pub(crate) fn blank_before_use(&self, tex: &wgpu::Texture) {
        self.to_blank.borrow_mut().push(tex.clone());
        if self.frame_depth.get() == 0 {
            drop(self.encoder("blank"));
        }
    }

    /// The next pass writes every texel of `tex` within `w` by `h` and within
    /// each of `from`, so a `tex` no larger than those need not be blanked.
    pub(crate) fn fills(&self, tex: &wgpu::Texture, w: u32, h: u32, from: &[&wgpu::Texture]) {
        let covers = |w: u32, h: u32| tex.width() <= w && tex.height() <= h;
        if covers(w, h) && from.iter().all(|t| covers(t.width(), t.height())) {
            self.to_blank.borrow_mut().retain(|t| t != tex);
        }
    }

    fn blank_waiting(&self, enc: &mut wgpu::CommandEncoder) {
        for tex in self.to_blank.take() {
            let view = tex.create_view(&Default::default());
            drop(enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("work-texture-clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            }));
        }
    }

    fn held(&self) -> Option<wgpu::CommandEncoder> {
        let mut held = self.frame.borrow_mut().take();
        if !self.to_blank.borrow().is_empty() {
            self.blank_waiting(held.get_or_insert_with(|| self.new_encoder("blank")));
        }
        held
    }

    pub(crate) fn recording(&self) -> bool {
        self.frame.try_borrow_mut().is_err()
    }

    #[must_use]
    pub fn work_textures_made(&self) -> u64 {
        self.work_made.get()
    }

    /// Submit whatever the batch holds right now and leave it open.
    ///
    /// For when something is about to *observe* the GPU: a command that has not
    /// been submitted has not run. Outside a batch this does nothing.
    pub fn flush(&self) {
        if let Some(enc) = self.held() {
            self.submit([enc.finish()]);
        }
    }

    /// Submit whatever the batch holds, as [`Self::flush`] does, and keep the
    /// card no more than [`BATCHES_IN_FLIGHT`] batches behind.
    ///
    /// **Why the wait.** A texture dropped while a frame is recorded is freed
    /// only once the card has run the commands that use it. Waiting for the
    /// oldest batch here holds at most a few Precomps' worth; a card that keeps
    /// up never waits.
    pub fn flush_paced(&self) {
        let Some(enc) = self.held() else {
            return;
        };
        let index = self.submit([enc.finish()]);
        self.pace(index);
    }

    #[must_use]
    pub fn flush_is_due(&self) -> bool {
        let enough = self.unsent.get() >= SENT_AFTER_AN_EFFECT;
        self.unified_memory && (enough || cfg!(not(target_os = "macos")))
    }

    pub fn flush_if_heavy(&self) {
        let most = (self.ledger.budget(lumit_budget::Tier::Vram) / UNSENT_SHARE).max(UNSENT_FLOOR);
        if self.in_frame() && self.unsent.get() > most {
            self.pool.let_go_of_frame();
            self.flush_paced();
        }
    }

    /// An encoder to record into.
    ///
    /// Inside a batch this is the frame's shared encoder and the returned guard
    /// submits nothing when it drops. Outside one it is a fresh encoder that is
    /// submitted on drop.
    ///
    /// The guard borrows the batch, so only one may be alive at a time: no
    /// caller holds an encoder across a nested pass.
    pub fn encoder(&self, label: &str) -> EncoderGuard<'_> {
        if self.frame_depth.get() == 0 {
            let mut enc = self.new_encoder(label);
            self.blank_waiting(&mut enc);
            return EncoderGuard {
                ctx: self,
                owned: Some(enc),
                batched: None,
            };
        }
        let mut slot = self.frame.borrow_mut();
        if slot.is_none() {
            self.passes_held.set(0);
        }
        let enc = slot.get_or_insert_with(|| self.new_encoder("frame"));
        self.blank_waiting(enc);
        self.passes_held.set(self.passes_held.get() + 1);
        EncoderGuard {
            ctx: self,
            owned: None,
            batched: Some(slot),
        }
    }

    pub(super) fn new_encoder(&self, label: &str) -> wgpu::CommandEncoder {
        self.device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some(label) })
    }
}

impl SharedGpu {
    pub fn build() -> Result<Self, GpuError> {
        let ctx = GpuContext::headless()?;
        Ok(Self {
            colour: ColourEngine::new(&ctx),
            compositor: Compositor::new(&ctx),
            fx: fx::FxEngine::new(&ctx),
            scope: scope::ScopeEngine::new(&ctx),
            ctx,
        })
    }

    pub fn reset(&self) {
        // A test that panicked mid-frame leaves the encoder open; the next
        // test starts on a closed one.
        self.ctx.frame.replace(None);
        self.ctx.to_blank.take();
        self.ctx.frame_depth.set(0);
        self.ctx.lending.borrow_mut().after.clear();
        // The pool belongs to the frame that was open, and that frame is gone —
        // and so does the ledger charge that accounts for it. A test that ended
        // between `begin_frame` and `end_frame` would otherwise hand the next
        // one a card the ledger believes is already half full, which is a
        // failure that moves about as tests are added.
        self.ctx.release_frame_memory();
        self.ctx.pool.let_go();
        self.compositor.drop_attachment();
        self.colour.drop_pack_room();
        // `release_frame_memory` latches the abandoned frame's overdraft as
        // "the last frame's"; the next test did not draw that frame.
        self.ctx.last_overdrawn.set(0);
        // The budgets too: a test that lowered one to reach a ceiling must not
        // leave every test after it renting a smaller card.
        self.ctx
            .ledger()
            .set_budget(lumit_budget::Tier::Vram, lumit_budget::DEFAULT_VRAM_BUDGET);
        self.ctx
            .ledger()
            .set_budget(lumit_budget::Tier::Ram, lumit_budget::DEFAULT_RAM_BUDGET);
        self.ctx.ledger().reset_statistics();
        // The last project's colour depth, which the effect engine in this
        // set was not built for.
        self.ctx.working.set(WORKING_FORMAT);
        self.fx.reset();
    }
}
