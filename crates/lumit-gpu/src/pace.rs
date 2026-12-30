use crate::GpuContext;
use std::sync::{Mutex, PoisonError};

const MOST_SHARED: u64 = 1 << 16;
const MOST_DISCRETE: u64 = 1 << 18;
const TARGET: f32 = 0.05;
const LONGEST: f32 = 0.4;
const GROWTH: u64 = 4;
const THICKEST: f32 = 64.0;
const UNEVEN: f32 = 8.0;
const FADES: f32 = 0.8;

#[derive(Clone, Copy, Default)]
struct Known {
    each: f32,
    peak: f32,
    least: f32,
}

impl Known {
    fn most(&self, patchy: bool) -> u64 {
        let likely = if patchy && self.peak < UNEVEN * self.least {
            THICKEST * self.least
        } else {
            self.peak
        };
        if likely <= 0.0 {
            return u64::MAX;
        }
        ((LONGEST / likely) as u64).max(1)
    }
}

pub(crate) struct Pace {
    known: Mutex<Known>,
    first: u64,
    patchy: bool,
}

impl Pace {
    pub(crate) fn starting_at(first: u64) -> Self {
        Self {
            known: Mutex::default(),
            first,
            patchy: false,
        }
    }

    pub(crate) fn patchy(first: u64) -> Self {
        Self {
            patchy: true,
            ..Self::starting_at(first)
        }
    }

    fn known(&self) -> Known {
        *self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn units(&self) -> u64 {
        let known = self.known();
        if known.each > 0.0 {
            ((TARGET / known.each) as u64).clamp(1, known.most(self.patchy))
        } else {
            self.first
        }
    }

    pub(crate) fn each(&self, shared: bool, marches: u64) -> u64 {
        (self.units().min(most_at_once(shared)) / marches.max(1)).max(256)
    }

    pub(crate) fn run(&self) -> Run<'_> {
        let known = self.known();
        Run {
            pace: self,
            next: self.units(),
            known: Known {
                each: 0.0,
                peak: known.peak * FADES,
                least: known.least,
            },
            fresh: known.each <= 0.0,
        }
    }
}

pub(crate) struct Run<'a> {
    pace: &'a Pace,
    next: u64,
    known: Known,
    fresh: bool,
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
        self.known.each = self.known.each.max(each);
        if !std::mem::take(&mut self.fresh) {
            self.known.peak = self.known.peak.max(each);
        }
        self.known.least = if self.known.least > 0.0 {
            self.known.least.min(each)
        } else {
            each
        };
        self.next = ((TARGET / each) as u64)
            .clamp(1, units.saturating_mul(GROWTH))
            .min(self.known.most(self.pace.patchy));
        *self
            .pace
            .known
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = self.known;
    }
}

fn most_at_once(shared: bool) -> u64 {
    if shared {
        MOST_SHARED
    } else {
        MOST_DISCRETE
    }
}

pub(crate) fn sent(size: (u32, u32), shared: bool, marches: u64) -> Vec<[u32; 4]> {
    tiles(size, (most_at_once(shared) / marches.max(1)).max(256))
}

pub(crate) fn bands((w, h): (u32, u32), shared: bool) -> Vec<[u32; 2]> {
    let most: u64 = if shared { 1 << 22 } else { 1 << 25 };
    #[cfg(any(test, feature = "test-fixtures"))]
    let most = crate::test_support::cut().map_or(most, |cut| cut as u64);
    let (across, down) = (u64::from(w.div_ceil(8)) * 64, h.div_ceil(8));
    let rows = (most / across.max(1)).clamp(1, u64::from(down.max(1))) as u32;
    (0..down)
        .step_by(rows as usize)
        .map(|from| [from, rows.min(down - from)])
        .collect()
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
    fn a_stretch_of_sky_never_leads_to_one_huge_job() {
        let (sky, thick) = (1e-7, 8e-6);
        let pace = Pace::patchy(1 << 12);
        for _ in 0..30 {
            let mut run = pace.run();
            for _ in 0..40 {
                run.took(run.next(), run.next() as f32 * sky);
            }
            assert!(run.next() as f32 * thick < 1.0);
            assert!(pace.units() as f32 * thick < 1.0);
        }
        let mut run = pace.run();
        run.took(run.next(), run.next() as f32 * thick);
        for _ in 0..40 {
            run.took(run.next(), run.next() as f32 * sky);
        }
        assert!(run.next() as f32 * thick <= 0.41);
    }

    #[test]
    fn a_run_of_nearly_free_jobs_never_leads_to_one_huge_one() {
        let pace = Pace::patchy(1 << 12);
        let mut run = pace.run();
        for _ in 0..40 {
            run.took(run.next(), run.next() as f32 * 1e-12);
        }
        assert!(run.next() > 1920 * 1080);
        for (shared, cap) in [(true, 65_536), (false, 262_144)] {
            for marches in [1, 4, 16] {
                let jobs = sent((1920, 1080), shared, marches);
                let most = jobs.iter().map(|t| u64::from(t[2]) * u64::from(t[3]));
                assert!(most.max().unwrap_or(0) * marches <= cap);
                assert!(pace.each(shared, marches) * marches <= cap);
            }
        }
    }

    #[test]
    fn bands_cover_the_picture_once() {
        for size in [
            (1920, 1080),
            (3840, 2160),
            (7680, 4320),
            (8192, 8192),
            (1, 1),
        ] {
            for shared in [true, false] {
                let got = bands(size, shared);
                let mut at = 0;
                for [from, rows] in got {
                    assert_eq!(from, at);
                    assert!(u64::from(rows * 8) * u64::from(size.0) <= 1 << 25);
                    at += rows;
                }
                assert_eq!(at, size.1.div_ceil(8));
            }
        }
        assert_eq!(bands((1920, 1080), true).len(), 1);
        assert!(bands((7680, 4320), true).len() >= 8);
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
