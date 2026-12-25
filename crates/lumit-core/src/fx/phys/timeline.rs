use crate::time::{Duration, FrameRate};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Timing {
    pub rate: FrameRate,
    pub warm_up: Duration,
    pub phase: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Span {
    pub begin: f64,
    pub end: f64,
    pub speed: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Clock {
    pub frame: i64,
    pub time: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shutter {
    pub open: f64,
    pub close: f64,
    pub first: usize,
    pub last: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ForceReach {
    pub kind: u32,
    pub radius: f32,
    pub core: f32,
    pub feather_inv: f32,
    pub p1: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Reach<'a> {
    pub base_step: f32,
    pub cell: Option<f32>,
    pub turbulence: f32,
    pub turbulence_octaves: u32,
    pub turbulence_scale: f32,
    pub turbulence_evolve: f32,
    pub detail: f32,
    pub detail_scale: f32,
    pub rise_speed: f32,
    pub rise_width: f32,
    pub emitter_swirl: f32,
    pub circle_radius: f32,
    pub forces: &'a [ForceReach],
    pub gust: f32,
    pub gust_hz: f32,
    pub converge_stirred: bool,
    pub twinkle: f32,
    pub twinkle_hz: f32,
    pub glint: f32,
    pub glint_rate: f32,
    pub floor_glow_smoothing: f32,
}

impl Timing {
    #[must_use]
    pub fn frame_seconds(&self) -> f64 {
        f64::from(self.rate.den()) / f64::from(self.rate.num())
    }

    #[must_use]
    pub fn warm_up_frames(&self) -> i64 {
        let n = i128::from(self.warm_up.0.num()) * i128::from(self.rate.num());
        let d = i128::from(self.warm_up.0.den()) * i128::from(self.rate.den());
        if n <= 0 || d <= 0 {
            return 0;
        }
        i64::try_from((2 * n + d) / (2 * d)).unwrap_or(i64::MAX)
    }
}

impl Clock {
    #[must_use]
    pub fn start(timing: &Timing) -> Clock {
        let frame = -timing.warm_up_frames();
        Clock {
            frame,
            time: (timing.phase / 360.0 + frame as f64) * timing.frame_seconds(),
        }
    }

    pub fn step(&mut self, timing: &Timing, speed: f32) -> Span {
        let speed = if self.frame < 0 {
            1.0
        } else if speed > 0.0 {
            f64::from(speed)
        } else {
            0.0
        };
        let begin = self.time;
        self.time = begin + speed * timing.frame_seconds();
        self.frame = self.frame.saturating_add(1);
        Span {
            begin,
            end: self.time,
            speed,
        }
    }
}

#[must_use]
pub fn window(fd: f64, speed: f64, angle: f64, real_time_blur: f64) -> f64 {
    let angle = if angle > 0.0 { angle } else { 0.0 };
    let keep = if real_time_blur > 0.0 {
        real_time_blur.min(1.0)
    } else {
        0.0
    };
    ((keep * (1.0 - speed) + speed) * (angle / 360.0) * fd).max(((angle * 0.001) / 360.0) * fd)
}

#[must_use]
pub fn shutter(
    timing: &Timing,
    spans: &[Span],
    angle: f64,
    real_time_blur: f64,
) -> Option<Shutter> {
    let now = spans.last()?;
    let fd = timing.frame_seconds();
    let a = angle.max(0.0) / 360.0;
    let close = (now.end - now.begin) * a + now.begin;
    let window = window(fd, now.speed, angle, real_time_blur);
    let eps = fd * 1e-6;
    let mut open = close - window;
    if (open - now.begin).abs() < eps {
        open = now.begin;
    }
    let first = spans
        .iter()
        .rposition(|s| s.begin - eps <= open)
        .unwrap_or(0);
    let last = spans
        .get(first..)
        .and_then(|tail| tail.iter().rposition(|s| s.begin < s.end))
        .map_or(first, |k| first + k);
    Some(Shutter {
        open,
        close,
        first,
        last,
    })
}

#[must_use]
pub fn coarse_step(r: &Reach) -> (f32, f32) {
    let h0 = r.base_step;
    let mut step = (h0 * 8.0).min(1.0 / 240.0).max(h0);
    let mut len = r.cell.map_or(1e6, |h| h.min(1e6));
    if r.turbulence > 0.0 {
        let o = r.turbulence_octaves.min(8).saturating_sub(1);
        let q = 2.03f32.powf(o as f32);
        len = len.min(r.turbulence_scale / q);
        if r.turbulence_evolve > 0.0 {
            step = step.min(0.1 / (r.turbulence_evolve * q));
        }
    }
    if r.detail > 0.0 && r.cell.is_some() {
        len = len.min(r.detail_scale);
    }
    if r.rise_speed != 0.0 && r.rise_width > 0.0 {
        len = len.min(r.rise_width * 0.5);
    }
    if r.emitter_swirl != 0.0 {
        len = len.min(r.circle_radius.max(0.01) * 0.5);
    }
    for f in r.forces {
        let mut k = if matches!(f.kind, 8 | 9) { 0.3 } else { 1.0 };
        match f.kind {
            1 | 2 => k = 0.24,
            3 => k = f.core / f.radius,
            4 => k = (3.0 / (f.radius * f.p1)).min(1.0),
            _ => {}
        }
        if (1..=7).contains(&f.kind) {
            k = k.min((1.0 / f.feather_inv).max(0.25));
        }
        len = len.min(f.radius.max(0.01) * 0.5 * k);
    }
    if r.gust > 0.0 && r.gust_hz > 0.0 {
        step = step.min(0.1 / r.gust_hz);
    }
    if r.converge_stirred {
        step = h0;
    }
    if r.twinkle > 0.0 {
        step = step.min(0.1 / r.twinkle_hz.max(1.0));
    }
    if r.glint > 0.0 {
        step = step.min(0.05 / r.glint_rate.max(0.1));
    }
    if r.floor_glow_smoothing > 0.0 {
        step = step.min(r.floor_glow_smoothing / 48.0);
    }
    (len, step)
}
