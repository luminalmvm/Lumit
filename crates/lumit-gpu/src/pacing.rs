//! Keeping the card from falling too far behind what has been handed to it.

/// Submissions handed to one device and not yet waited for, oldest first.
/// Shared by every handle on the device, because it is the one card that
/// falls behind.
pub(crate) type Behind =
    std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<wgpu::SubmissionIndex>>>;

const EFFECT_BATCH_PASSES: u32 = 12;

impl crate::GpuContext {
    /// How many submissions a device is left with before [`crate::GpuContext::submit`]
    /// waits for the oldest.
    ///
    /// The driver keeps the command buffers of every submission until the card has
    /// run it, and keeps them for reuse afterwards in a pool that never shrinks. A
    /// frame with Echo over motion-blurred layers made hundreds of submissions
    /// faster than the card ran them, and the process grew by gigabytes outside any
    /// count the ledger keeps. A card that keeps up never waits here.
    ///
    /// Two was as slow as no limit, and eight and more let that project grow
    /// again. A card on the computer's own memory draws faster with six.
    pub(crate) fn submits_in_flight(&self) -> usize {
        if self.unified_memory || cfg!(target_os = "macos") {
            6
        } else {
            4
        }
    }

    #[must_use]
    pub fn effect_batch_full(&self) -> bool {
        self.unified_memory
            && !cfg!(target_os = "macos")
            && self.passes_held.get() >= EFFECT_BATCH_PASSES
    }

    /// Note `index` in `behind`, and wait for the oldest once more than `most`
    /// are there.
    pub(crate) fn keep_within(&self, behind: &Behind, index: wgpu::SubmissionIndex, most: usize) {
        // The lock is let go before the wait: another handle meanwhile waits
        // for its own oldest, not for this one.
        let oldest = {
            let Ok(mut queue) = behind.lock() else {
                return;
            };
            queue.push_back(index);
            if queue.len() <= most {
                return;
            }
            queue.pop_front()
        };
        // A lost device answers no wait.
        if let Some(oldest) = oldest.filter(|_| !self.device_lost()) {
            let done = self
                .device
                .poll(wgpu::Maintain::WaitForSubmissionIndex(oldest));
            self.forget_finished(done);
        }
    }
}

impl crate::GpuContext {
    #[must_use]
    pub fn in_frame(&self) -> bool {
        self.frame_depth.get() > 0
    }

    fn card_full(&self) -> bool {
        let budget = self.ledger.budget(lumit_budget::Tier::Vram);
        let Some((allocated, _)) = self.allocator_bytes() else {
            return false;
        };
        self.note_card(allocated);
        budget > 0 && allocated > budget / 4 * 3
    }

    pub(crate) fn pace(&self, index: wgpu::SubmissionIndex) {
        if self.card_full() {
            self.settle();
            return;
        }
        self.keep_within(&self.batches_in_flight, index, crate::BATCHES_IN_FLIGHT);
    }
}
