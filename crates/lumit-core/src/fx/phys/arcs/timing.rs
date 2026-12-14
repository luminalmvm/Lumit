use super::mix::h;
use super::{ArcMode, ArcSettings};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Timing {
    pub light: f64,
    pub first_light: f64,
    pub lead: f32,
    pub lead_light: f32,
    pub event: i64,
    pub age: f64,
    pub at: f64,
    pub active: bool,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            light: 0.0,
            first_light: 0.0,
            lead: 1.0,
            lead_light: 0.0,
            event: -1,
            age: 0.0,
            at: 0.0,
            active: false,
        }
    }
}

fn start_of(s: &ArcSettings) -> f64 {
    let v = f64::from(s.start);
    if 0.0 <= v {
        v
    } else {
        0.0
    }
}

fn events(s: &ArcSettings, seed: u32, tq: f64, lo: f64, hi: f64, at: &mut f64) -> i64 {
    let stop = f64::from(s.stop);
    let start = start_of(s);
    if tq < start {
        return -1;
    }
    *at = start;
    if s.rate <= 0.0 {
        return 0;
    }
    let mut k = 0i64;
    let inv = 1.0 / f64::from(s.rate);
    let span = hi - lo;
    let mut next = (h(seed, 0, 1) * span + lo) * inv + start;
    while next <= tq {
        if stop < next || 2_000_000 < k {
            return k;
        }
        k += 1;
        *at = next;
        next += (h(seed, k, 1) * span + lo) * inv;
    }
    k
}

fn smooth(x: f64) -> f64 {
    (3.0 - (x + x)) * x * x
}

fn flicker(s: &ArcSettings, seed: u32, tm: f64) -> f64 {
    let x41 = tm * 41.0;
    let f41 = x41.floor();
    let s41 = smooth(x41 - f41);
    let x13 = tm * 13.0;
    let f13 = x13.floor();
    let s13 = smooth(x13 - f13);
    let (i41, i13) = (f41 as i64, f13 as i64);
    let a = seed ^ 0x3A1;
    let n41 = h(a, i41 + 1, 7) * s41 + h(a, i41, 7) * (1.0 - s41);
    let b = seed ^ 0x7C5;
    let n13 = h(b, i13 + 1, 7) * s13 + h(b, i13, 7) * (1.0 - s13);
    let f = (((n13 + n13) - 1.0) * 0.4 + ((n41 + n41) - 1.0) * 0.6) * f64::from(s.flicker) + 1.0;
    if f <= 0.05 {
        0.05
    } else {
        f
    }
}

fn steady(s: &ArcSettings, seed: u32, t0: f64, t1: f64, r: &mut Timing) {
    let tm = (t0 + t1) * 0.5;
    let start = start_of(s);
    let stop = f64::from(s.stop);
    let a = if start <= t0 { t0 } else { start };
    let q = if start <= tm { tm } else { start };
    let b = if t1 <= stop { t1 } else { stop };
    let q = if q <= stop { q } else { stop };
    let mut at = start;
    let k = events(s, seed, q, 0.3, 1.7, &mut at);
    r.event = k;
    if 0.0 < s.cycle {
        let cycle = f64::from(s.cycle);
        let n = (q / cycle).floor();
        let c = n * cycle;
        if at < c {
            r.event = k
                .wrapping_mul(1_000_003)
                .wrapping_add(1)
                .wrapping_add(n as i64);
            at = c;
        }
    }
    r.at = at;
    r.age = tm - at;
    if t0 < t1 {
        if b <= a {
            return;
        }
    } else if tm < start || stop < tm {
        return;
    }
    let f = flicker(s, seed, tm);
    let span = if t0 < t1 { b - a } else { 1.0 };
    let light = if 0.0 < s.mains_hum {
        let w = f64::from(s.mains_hum) * std::f64::consts::TAU;
        if t0 < t1 {
            let g = |x: f64| (x * 0.375 - (x + x).sin() * 0.25) + (x * 4.0).sin() * 0.031_25;
            f * ((g(b * w) - g(a * w)) / (w * 0.375))
        } else {
            f * ((w * tm).sin().powf(4.0) / 0.375)
        }
    } else {
        f * span
    };
    r.light = light;
    r.first_light = light;
    r.active = true;
}

fn latest_pop(seed: u32, rate: f64, start: f64, t: f64, at: &mut f64) -> i64 {
    let mut j = (rate * t).floor() as i64;
    let end = j - 64;
    while end < j {
        if 1.0 / 6.0 <= h(seed ^ 0x5A5A, j, 1) {
            let tp = (h(seed ^ 0x5A5A, j, 2) * 0.95 + j as f64) / rate;
            *at = tp;
            if tp <= t {
                if j < 0 || tp < start {
                    return -1;
                }
                return j;
            }
        }
        j -= 1;
    }
    -1
}

fn next_pop(seed: u32, from: i64, rate: f64, at: &mut f64) -> i64 {
    let mut j = from + 1;
    while j <= from + 64 {
        if 1.0 / 6.0 <= h(seed ^ 0x5A5A, j, 1) {
            *at = (h(seed ^ 0x5A5A, j, 2) * 0.95 + j as f64) / rate;
            return j;
        }
        j += 1;
    }
    *at = 1e300;
    -1
}

fn crackle(s: &ArcSettings, seed: u32, t0: f64, t1: f64, r: &mut Timing) {
    let tm = (t0 + t1) * 0.5;
    let start = start_of(s);
    let stop = f64::from(s.stop);
    let fl = f64::from(s.flicker);
    let fl = if fl <= 0.0 { 0.0 } else { fl };
    let fl = if 1.0 <= fl { 1.0 } else { fl };
    let rate = f64::from(s.speed);
    let rate = if rate <= 0.001 { 0.001 } else { rate } * 20.0;
    let q = if start <= tm { tm } else { start };
    let q = if q <= stop { q } else { stop };
    let mut at = 0.0;
    let k = latest_pop(seed, rate, start, q, &mut at);
    r.event = k;
    r.at = at;
    r.age = tm - at;
    let gain = |j: i64| h(seed ^ 0x5EED, j, 9) * 0.8 + 0.6;
    if t0 < t1 {
        let b = if t1 <= stop { t1 } else { stop };
        let a = if start <= t0 { t0 } else { start };
        if b <= a {
            return;
        }
        let mut pop_at = 0.0;
        let mut cur = latest_pop(seed, rate, start, a, &mut pop_at);
        let from = if cur < 0 {
            ((a * rate).floor() as i64) - 1
        } else {
            cur
        };
        let mut next_at = 0.0;
        let mut nxt = next_pop(seed, from, rate, &mut next_at);
        let mut lo = a;
        let mut sum = 0.0;
        loop {
            let hi = if next_at <= b { next_at } else { b };
            if -1 < cur && lo < hi {
                let e0 = (-(lo - pop_at) / 0.006).exp();
                let e1 = (-(hi - pop_at) / 0.006).exp();
                sum += gain(cur) * (((e0 - e1) * fl) / rate + (hi - lo) * (1.0 - fl));
            }
            if nxt < 0 || b <= next_at {
                break;
            }
            lo = if next_at <= a { a } else { next_at };
            cur = if start <= next_at { nxt } else { -1 };
            pop_at = next_at;
            nxt = next_pop(seed, nxt, rate, &mut next_at);
            if b <= lo {
                break;
            }
        }
        r.light = sum;
        r.first_light = sum;
        r.active = 0.0 < sum;
    } else if start <= tm && tm <= stop && -1 < k {
        let e = (-r.age / 0.006).exp();
        let light = gain(k) * ((e * fl) / (rate * 0.006) + (1.0 - fl));
        r.light = light;
        r.first_light = light;
        r.active = true;
    }
}

fn pulse(a: f64, b: f64, fast: f64, slow: f64, mix: f64) -> f64 {
    let a = if 0.0 <= a { a } else { 0.0 };
    let b = if 0.0 <= b { b } else { 0.0 };
    if a < b {
        let f = (-a / fast).exp() - (-b / fast).exp();
        let g = (-a / slow).exp() - (-b / slow).exp();
        (f * (1.0 - mix) + g * mix) * 0.01
    } else {
        0.0
    }
}

fn strike(s: &ArcSettings, seed: u32, t0: f64, t1: f64, r: &mut Timing) {
    let tm = (t0 + t1) * 0.5;
    let tq = if t1 <= t0 { tm } else { t1 };
    let mut tf = 0.0;
    let k = events(s, seed, tq, 0.4, 1.6, &mut tf);
    if k < 0 {
        return;
    }
    r.at = tf;
    r.event = k;
    r.age = tm - tf;
    let lead_in = (h(seed, k, 2) * 0.4 + 0.8) * f64::from(s.lead_in);
    let lead_in = if lead_in <= 0.0001 { 0.0001 } else { lead_in };
    let lead = (tm - tf) / lead_in;
    let lead = if lead <= 0.0 { 0.0 } else { lead };
    r.lead = (if 1.0 <= lead { 1.0 } else { lead }) as f32;
    let mut ts = lead_in + tf;
    let lo = if tf <= t0 { t0 } else { tf };
    let hi = if t1 <= ts { t1 } else { ts };
    if hi <= lo {
        if t1 <= t0 && tf <= tm && tm <= ts {
            r.lead_light = 0.03;
        }
    } else {
        r.lead_light = ((hi - lo) * 0.03) as f32;
    }
    let set = s.strokes;
    let n = ((h(seed, k, 3) * f64::from(set)) as i32).wrapping_add(1);
    let n = if set <= n { set } else { n }.max(1);
    let tau = f64::from(s.afterglow);
    let tau = if tau <= 0.0001 { 0.0001 } else { tau };
    for i in 0..n {
        let weight = if i == 0 {
            1.0
        } else {
            let a = (i + 10) as u32;
            ts += h(seed, k, a) * 0.07 + 0.02;
            h(seed, k, (i + 40) as u32) * 0.5 + 0.35
        };
        if t1 <= t0 {
            if ts <= tm {
                let d = tm - ts;
                let fast = (-d / 0.0015).exp();
                let slow = (-d / tau).exp();
                r.light += ((slow * 0.35) / tau + (fast * 0.65) / 0.0015) * weight * 0.01;
                if i == 0 {
                    let tail = (-d / (tau * 0.3)).exp();
                    r.first_light += ((tail * 0.25) / (tau * 0.3) + (fast * 0.75) / 0.0015) * 0.01;
                }
            }
        } else {
            r.light += pulse(t0 - ts, t1 - ts, 0.0015, tau, 0.35) * weight;
            if i == 0 {
                r.first_light += pulse(t0 - ts, t1 - ts, 0.0015, tau * 0.3, 0.25);
            }
        }
    }
    r.active = 0.0 < r.light || 0.0 < r.first_light || 0.0 < r.lead_light;
}

#[must_use]
pub fn timing(s: &ArcSettings, seed: u32, t0: f64, t1: f64) -> Timing {
    let mut r = Timing::default();
    match s.mode {
        ArcMode::Steady => steady(s, seed, t0, t1, &mut r),
        ArcMode::Crackle => crackle(s, seed, t0, t1, &mut r),
        ArcMode::Strike => strike(s, seed, t0, t1, &mut r),
        ArcMode::Off => {}
    }
    r
}
