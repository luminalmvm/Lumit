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
