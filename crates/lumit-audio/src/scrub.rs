use super::{
    pack_scrub, AudioEngine, Burst, Scrub, Shared, SCRUB_DRAG, SCRUB_LEN_BITS, SCRUB_PENDING,
};
use std::sync::atomic::Ordering::{Acquire, Relaxed, Release};

const END_DRAG: u64 = SCRUB_DRAG;

pub(super) fn request(samples: std::ops::Range<usize>, dragging: bool) -> u64 {
    let flags = if dragging { SCRUB_DRAG } else { 0 };
    pack_scrub(samples.start, samples.len()) | flags | SCRUB_PENDING
}

impl AudioEngine {
    pub fn scrub(&self, samples: std::ops::Range<usize>, dragging: bool) {
        if self.is_playing() || samples.is_empty() {
            return;
        }
        self.shared.scrub.store(request(samples, dragging), Release);
        self.wake();
    }

    pub fn end_scrub(&self) {
        let _ = self.shared.scrub.fetch_update(Release, Relaxed, |current| {
            (current == 0 || current & SCRUB_DRAG != 0).then_some(END_DRAG)
        });
    }
}

impl Scrub {
    pub(super) fn take_request(&mut self, shared: &Shared) {
        let asked = shared.scrub.load(Acquire);
        if asked == 0
            || asked & SCRUB_PENDING != 0
            || shared
                .scrub
                .compare_exchange(asked, 0, Relaxed, Relaxed)
                .is_err()
        {
            return;
        }
        if asked == END_DRAG {
            if self.now.dragging {
                self.now.left = self.now.left.min(self.ramp);
            }
            return;
        }
        let dragging = asked & SCRUB_DRAG != 0;
        let at = ((asked & !SCRUB_DRAG) >> SCRUB_LEN_BITS) as usize;
        let left = (asked & ((1 << SCRUB_LEN_BITS) - 1)) as usize;
        self.now = Burst {
            at,
            left,
            dragging,
            played: 0,
            from: if self.now.left > 0 {
                self.now.last
            } else {
                [0.0; 2]
            },
            last: [0.0; 2],
        };
    }
}

impl Burst {
    pub(super) fn advance(&mut self, samples: &[f32], ramp: usize) -> [f32; 2] {
        let up = self.played.min(ramp) as f32 / ramp as f32;
        let down = (self.left - 1).min(ramp) as f32 / ramp as f32;
        for ((last, from), sample) in self.last.iter_mut().zip(self.from).zip(samples) {
            *last = (from * (1.0 - up) + sample * up) * down;
        }
        self.at += 1;
        self.played += 1;
        self.left -= 1;
        self.last
    }
}
