use super::QUEUE_JOBS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Queue {
    pub each: u32,
    pub hold: u32,
}

impl Queue {
    #[must_use]
    pub fn for_steps(steps: f64) -> Self {
        let each = (steps.max(0.0) / 3.0).ceil().min(11.0) as u32 + 1;
        Self {
            each: each.max(4),
            hold: QUEUE_JOBS / 2,
        }
    }

    #[must_use]
    pub fn per_cut(self) -> u32 {
        (QUEUE_JOBS - self.hold) / self.each.max(1)
    }
}
