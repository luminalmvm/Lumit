//! Keeping the card from falling too far behind what has been handed to it.

#[cfg(all(feature = "gpu-trace", not(target_arch = "wasm32")))]
use crate::gpu_trace;
use crate::{BATCHES_IN_FLIGHT, FRAMES_IN_FLIGHT};

const SENT_AFTER_AN_EFFECT: u64 = 128 << 20;

/// Submissions handed to one device and not yet waited for, oldest first.
/// Shared by every handle on the device, because it is the one card that
/// falls behind.
pub(crate) type Behind =
    std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<wgpu::SubmissionIndex>>>;

/// How many submissions a device is left with before [`crate::GpuContext::submit`]
/// waits for the oldest.
///
/// The driver keeps the command buffers of every submission until the card has
/// run it, and keeps them for reuse afterwards in a pool that never shrinks. A
/// frame with Echo over motion-blurred layers made hundreds of submissions
/// faster than the card ran them, and the process grew by gigabytes outside any
/// count the ledger keeps. A card that keeps up never waits here.
///
/// Four was measured on that project: it held the process flat and exported
/// faster than no limit at all. Two was as slow as no limit, and eight and
/// more let it grow again. A Mac draws faster with six, where it has room.
pub(crate) fn submits_in_flight() -> usize {
    submits_for(cfg!(target_os = "macos"), lumit_budget::machine().1)
}

const fn submits_for(mac: bool, memory: u64) -> usize {
    if mac && memory >= 16 << 30 {
        6
    } else {
        4
    }
}

#[test]
fn a_small_mac_keeps_fewer_submissions_waiting() {
    let gb = |n: u64| n << 30;
    let waiting = [0, 8, 16, 64].map(|n| submits_for(true, gb(n)));
    assert_eq!(waiting, [4, 4, 6, 6]);
    assert_eq!(submits_for(false, gb(64)), 4);
}

impl crate::GpuContext {
    /// Note `index` in `behind`, and wait for the oldest once more than `most`
    /// are there.
    pub(crate) fn keep_within(
        &self,
        behind: &Behind,
        index: wgpu::SubmissionIndex,
        most: usize,
        _kind: &'static str,
    ) {
        // The lock is let go before the wait: another handle meanwhile waits
        // for its own oldest, not for this one.
        let oldest = {
            let Ok(mut queue) = behind.lock() else {
                return;
            };
            queue.push_back(index);
            let retire = queue.len().saturating_sub(most);
            let mut retired = queue.drain(..retire);
            retired.next_back()
        };
        // A lost device answers no wait.
        if let Some(oldest) = oldest.filter(|_| !self.device_lost()) {
            #[cfg(all(feature = "gpu-trace", not(target_arch = "wasm32")))]
            let started = crate::gpu_trace::native::waiting();
            let done = self
                .device
                .poll(wgpu::Maintain::WaitForSubmissionIndex(oldest));
            self.forget_finished(done);
            #[cfg(all(feature = "gpu-trace", not(target_arch = "wasm32")))]
            if let Some(started) = started {
                crate::gpu_trace::native::waited(_kind, started);
            }
        }
    }

    #[must_use]
    pub fn child_composite(&self) -> Self {
        let mut child = self.clone_handle();
        if self.in_frame() {
            child.subcomposite = true;
            self.pass_frame_credit(&child);
        }
        child
    }

    /// Hand one command buffer to the driver, counting it (see
    /// [`Self::submits_so_far`]). Every submission in the engine comes through
    /// here.
    pub fn submit(
        &self,
        buffers: impl IntoIterator<Item = wgpu::CommandBuffer>,
    ) -> wgpu::SubmissionIndex {
        self.submit_paced(buffers, submits_in_flight())
    }

    pub fn submit_viewer_release(&self, buffer: wgpu::CommandBuffer) {
        let allowance = if self.vram_pressure() == lumit_budget::Pressure::Easy {
            submits_in_flight() + 1
        } else {
            submits_in_flight()
        };
        self.submit_paced([buffer], allowance);
    }

    fn submit_paced(
        &self,
        buffers: impl IntoIterator<Item = wgpu::CommandBuffer>,
        allowance: usize,
    ) -> wgpu::SubmissionIndex {
        #[cfg(all(feature = "gpu-trace", not(target_arch = "wasm32")))]
        let started = gpu_trace::native::waiting();
        self.unmap_staging();
        self.upload_uniforms();
        self.send_lent();
        let mut n = 0u64;
        let index = self.queue.submit(buffers.into_iter().inspect(|_| n += 1));
        self.return_staging();
        self.return_lent();
        self.release_image_views();
        #[cfg(all(feature = "gpu-trace", not(target_arch = "wasm32")))]
        if let Some(started) = started {
            gpu_trace::native::submitted(started);
        }
        *self.last_submission.borrow_mut() = Some(index.clone());
        self.keep_within(
            &self.submitted,
            index.clone(),
            allowance,
            "submission waits",
        );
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

    pub(super) fn wait_for_frames_behind(&self) {
        let closed = self.last_submission.borrow_mut().take();
        if let Some(closed) = closed {
            self.keep_within(
                &self.frames_in_flight,
                closed,
                FRAMES_IN_FLIGHT,
                "frame waits",
            );
        }
    }

    #[must_use]
    pub fn hand_over(&self) -> Option<wgpu::SubmissionIndex> {
        cfg!(target_os = "macos").then(|| {
            self.flush();
            self.queue.submit([])
        })
    }

    #[must_use]
    pub fn flush_is_due(&self) -> bool {
        let enough = self.unsent.get() >= SENT_AFTER_AN_EFFECT;
        self.unified_memory && (enough || cfg!(not(target_os = "macos")))
    }

    #[must_use]
    pub fn frames_in_flight(&self) -> usize {
        self.frames_in_flight
            .lock()
            .map_or(0, |frames| frames.len())
    }

    /// Submit whatever the batch holds, as [`Self::flush`] does, and keep the
    /// card no more than [`BATCHES_IN_FLIGHT`] batches behind.
    ///
    /// **Why the wait.** A texture dropped while a frame is recorded is freed
    /// only once the card has run the commands that use it. Handing a batch
    /// over is not running it: a frame of heavy Precomps recorded each
    /// Precomp, handed it over and went on to the next while the card was
    /// still on the first, so every one of their working pictures was alive at
    /// once. One frame of a test project reached 10 GB on a 12 GB card, and
    /// the card ran out. Waiting for the oldest batch here holds at most a few
    /// Precomps' worth; a card that keeps up never waits.
    pub fn flush_paced(&self) {
        self.unsent.set(0);
        let held = self.frame.borrow_mut().take();
        let Some(enc) = held else {
            return;
        };
        let index = self.submit([enc.finish()]);
        self.pace(index);
    }
}

impl crate::GpuContext {
    #[must_use]
    pub fn in_frame(&self) -> bool {
        self.frame_depth.get() > 0
    }

    #[must_use]
    pub fn inside_frame(&self) -> bool {
        self.in_frame() || self.subcomposite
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
        self.keep_within(
            &self.batches_in_flight,
            index,
            BATCHES_IN_FLIGHT,
            "batch waits",
        );
    }
}

impl crate::GpuContext {
    pub fn flush_if_heavy(&self) {
        let most = (self.ledger.budget(lumit_budget::Tier::Vram) / 16).max(256 << 20);
        if self.in_frame() && self.unsent.get() > most {
            self.pool.borrow_mut().clear();
            self.flush_paced();
        }
    }
}
