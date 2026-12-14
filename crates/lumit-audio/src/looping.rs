use super::{ClockHandle, Ordering};

pub(super) struct Span {
    pub(super) first: usize,
    pub(super) end: usize,
}

impl Span {
    pub(super) fn new(first: usize, end: usize) -> Option<Self> {
        (first < end).then_some(Self { first, end })
    }

    pub(super) fn frame(&self, position: usize) -> usize {
        if position < self.end {
            return position;
        }
        self.first + (position - self.end) % (self.end - self.first)
    }

    pub(super) fn block(&self, position: usize) -> (usize, usize) {
        let frame = self.frame(position);
        (frame, self.end - frame)
    }

    pub(super) fn audible(&self, position: f64) -> f64 {
        if position < self.end as f64 {
            return position;
        }
        self.first as f64 + (position - self.end as f64) % (self.end - self.first) as f64
    }
}

impl ClockHandle {
    #[must_use]
    pub fn seconds(&self) -> f64 {
        let rate = f64::from(self.device_rate);
        let seconds = self.timeline_seconds();
        self.shared
            .looping
            .load()
            .as_ref()
            .map_or(seconds, |span| span.audible(seconds * rate) / rate)
    }

    #[must_use]
    pub fn timeline_seconds(&self) -> f64 {
        self.shared.clock_frames(self.device_rate) / f64::from(self.device_rate)
    }

    #[must_use]
    pub fn is_playing(&self) -> bool {
        self.shared.playing.load(Ordering::Relaxed)
    }

    #[must_use]
    pub fn starved_frames(&self) -> u64 {
        self.shared.starved.load(Ordering::Relaxed)
    }

    #[must_use]
    pub fn playhead_frames(&self) -> usize {
        self.shared.mix_position()
    }

    #[must_use]
    pub fn device_rate(&self) -> u32 {
        self.device_rate
    }

    #[must_use]
    pub fn output_latency_seconds(&self) -> f64 {
        f64::from(self.shared.latency_frames()) / f64::from(self.device_rate.max(1))
    }

    #[must_use]
    pub fn device_lost(&self) -> bool {
        self.shared.device_lost.load(Ordering::Relaxed)
    }
}
