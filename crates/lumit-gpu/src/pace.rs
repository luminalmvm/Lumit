use crate::GpuContext;
use std::sync::atomic::{AtomicU32, Ordering};

const TARGET: f32 = 0.05;
const GROWTH: u64 = 4;

pub(crate) struct Pace {
    seconds: AtomicU32,
    first: u64,
}

impl Pace {
    pub(crate) fn starting_at(first: u64) -> Self {
        Self {
            seconds: AtomicU32::new(0),
            first,
        }
    }

    pub(crate) fn units(&self) -> u64 {
        let each = f32::from_bits(self.seconds.load(Ordering::Relaxed));
        if each > 0.0 {
            ((TARGET / each) as u64).max(1)
        } else {
            self.first
        }
    }

    pub(crate) fn run(&self) -> Run<'_> {
        Run {
            pace: self,
            next: self.units(),
            worst: 0.0,
        }
    }
}

pub(crate) struct Run<'a> {
    pace: &'a Pace,
    next: u64,
    worst: f32,
}

impl Run<'_> {
    pub(crate) fn next(&self) -> u64 {
        self.next
    }

    pub(crate) fn timed(&mut self, ctx: &GpuContext, units: u64, draw: impl FnOnce()) {
        ctx.flush();
        let _ = ctx.device.poll(wgpu::Maintain::Wait);
        let began = web_time::Instant::now();
        draw();
        ctx.flush();
        let _ = ctx.device.poll(wgpu::Maintain::Wait);
        self.took(units, began.elapsed().as_secs_f32());
    }

    fn took(&mut self, units: u64, seconds: f32) {
        let units = units.max(1);
        let each = seconds.max(1e-6) / units as f32;
        self.worst = self.worst.max(each);
        self.next = ((TARGET / each) as u64).clamp(1, units.saturating_mul(GROWTH));
        self.pace
            .seconds
            .store(self.worst.to_bits(), Ordering::Relaxed);
    }
}

pub(crate) fn tiles((w, h): (u32, u32), each: u64) -> Vec<[u32; 4]> {
    if u64::from(w) * u64::from(h) <= each {
        return vec![[0, 0, w, h]];
    }
    let side = ((each as f64).sqrt() as u32).max(16);
    let wide = (each / u64::from(side.min(h))).max(16).min(u64::from(w)) as u32;
    (0..h)
        .step_by(side as usize)
        .flat_map(|y| {
            (0..w)
                .step_by(wide as usize)
                .map(move |x| [x, y, wide.min(w - x), side.min(h - y)])
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_card_gets_small_jobs_and_a_quick_one_never_jumps() {
        let pace = Pace::starting_at(100);
        let mut run = pace.run();
        assert_eq!(run.next(), 100);
        run.took(100, 0.001);
        assert_eq!(run.next(), 400);
        run.took(400, 1.0);
        assert!(run.next() <= 20);
        assert!(pace.units() <= 20);
    }

    #[test]
    fn tiles_cover_the_picture_once() {
        for (size, each) in [((1920, 1080), 5000), ((7, 900), 64), ((640, 360), 1 << 20)] {
            let got = tiles(size, each);
            let area: u64 = got.iter().map(|t| u64::from(t[2]) * u64::from(t[3])).sum();
            assert_eq!(area, u64::from(size.0) * u64::from(size.1));
            assert!(got
                .iter()
                .all(|t| t[0] + t[2] <= size.0 && t[1] + t[3] <= size.1));
        }
    }
}
