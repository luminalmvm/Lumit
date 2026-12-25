pub mod crackle;
pub mod lattice;
pub mod light;
pub mod mix;
pub mod place;
pub mod steady;
pub mod strike;
pub mod timing;

#[cfg(test)]
mod tests;

use mix::{len, max0, narrow, norm, sub, writhe_sum, V3};
use timing::Timing;

use super::settings::Settings;
use super::twin::{mix32, Vec3};

pub const MAX_SEGMENTS: usize = 1 << 18;

pub type Bolts<'a> = &'a dyn Fn(&ArcSettings, u32, i32) -> Option<std::sync::Arc<Vec<Segment>>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ArcMode {
    #[default]
    Off,
    Steady,
    Strike,
    Crackle,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArcSettings {
    pub mode: ArcMode,
    pub ev: f32,
    pub temperature: f32,
    pub width: f32,
    pub sheath: f32,
    pub sheath_light: f32,
    pub color: [f32; 3],
    pub branch: f32,
    pub branch_light: f32,
    pub rough: f32,
    pub detail: i32,
    pub curve: f32,
    pub bolts: i32,
    pub spread: f32,
    pub forks: i32,
    pub subforks: i32,
    pub fork_angle: f32,
    pub fork_length: f32,
    pub fork_width: f32,
    pub speed: f32,
    pub flicker: f32,
    pub lift: f32,
    pub mains_hum: f32,
    pub rate: f32,
    pub strokes: i32,
    pub lead_in: f32,
    pub afterglow: f32,
    pub writhe: f32,
    pub blur: f32,
    pub drift: [f32; 3],
    pub cycle: f32,
    pub start: f32,
    pub stop: f32,
    pub neutral_kelvin: f32,
}

impl Default for ArcSettings {
    fn default() -> Self {
        Self {
            mode: ArcMode::Off,
            ev: 0.0,
            temperature: 9000.0,
            width: 0.004,
            sheath: 2.5,
            sheath_light: 0.5,
            color: [0.5, 0.35, 1.0],
            branch: 0.4,
            branch_light: 0.08,
            rough: 1.0,
            detail: 40,
            curve: 1.0,
            bolts: 1,
            spread: 0.0,
            forks: 6,
            subforks: 1,
            fork_angle: 60.0,
            fork_length: 0.35,
            fork_width: 0.6,
            speed: 1.0,
            flicker: 0.3,
            lift: 0.3,
            mains_hum: 0.0,
            rate: 4.0,
            strokes: 4,
            lead_in: 0.12,
            afterglow: 0.06,
            writhe: 0.6,
            blur: 0.0,
            drift: [0.0; 3],
            cycle: 0.0,
            start: -1000.0,
            stop: 1e6,
            neutral_kelvin: 5600.0,
        }
    }
}

impl ArcSettings {
    #[must_use]
    pub fn of(s: &Settings) -> Self {
        let mode = match (s.shape, s.bolt_kind) {
            (4, 1) => ArcMode::Steady,
            (4, 2) => ArcMode::Strike,
            (4, 3) => ArcMode::Crackle,
            _ => ArcMode::Off,
        };
        Self {
            mode,
            ev: s.bolt_brightness,
            temperature: s.bolt_kelvin,
            width: s.bolt_core,
            sheath: s.bolt_glow_width,
            sheath_light: s.bolt_glow_light,
            color: s.bolt_glow_colour,
            branch: s.bolt_branching,
            branch_light: s.bolt_branch_light,
            rough: s.bolt_roughness,
            detail: s.bolt_points,
            curve: s.bolt_bend,
            bolts: s.bolt_count,
            spread: s.bolt_end_spread,
            forks: s.bolt_branches,
            subforks: s.bolt_twigs,
            fork_angle: s.bolt_branch_angle,
            fork_length: s.bolt_branch_length,
            fork_width: s.bolt_branch_width,
            speed: s.bolt_pace,
            flicker: s.bolt_flicker,
            lift: s.bolt_rise,
            mains_hum: s.bolt_mains_hum,
            rate: s.bolt_strike_rate,
            strokes: s.bolt_strokes,
            lead_in: s.bolt_lead_in,
            afterglow: s.bolt_afterglow,
            writhe: s.bolt_variation,
            blur: s.bolt_blur,
            drift: s.bolt_drift,
            cycle: s.path_loop,
            start: s.births_from,
            stop: s.births_until,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SegmentKind {
    Branch,
    Main,
    Stub,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment {
    pub p0: Vec3,
    pub p1: Vec3,
    pub bright: f32,
    pub width: f32,
    pub lead: f32,
    pub kind: SegmentKind,
}

impl Segment {
    #[must_use]
    pub fn new(p0: Vec3, p1: Vec3, bright: f32, width: f32, kind: SegmentKind) -> Self {
        Self {
            p0,
            p1,
            bright,
            width,
            lead: 0.0,
            kind,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ends {
    pub open: [Vec3; 2],
    pub close: [Vec3; 2],
    pub times: [f64; 2],
}

impl Ends {
    #[must_use]
    pub fn at(&self, t: f64) -> [Vec3; 2] {
        let [t0, t1] = self.times;
        let f = if t1 <= t0 {
            0.0
        } else {
            let f = (t - t0) / (t1 - t0);
            let f = if f <= -2.0 { -2.0 } else { f };
            (if 3.0 <= f { 3.0 } else { f }) as f32
        };
        let lerp = |a: Vec3, b: Vec3| {
            [
                (b[0] - a[0]) * f + a[0],
                (b[1] - a[1]) * f + a[1],
                (b[2] - a[2]) * f + a[2],
            ]
        };
        [
            lerp(self.open[0], self.close[0]),
            lerp(self.open[1], self.close[1]),
        ]
    }

    #[must_use]
    pub fn middle(&self) -> [Vec3; 2] {
        let half = |a: Vec3, b: Vec3| {
            [
                (b[0] - a[0]) * 0.5 + a[0],
                (b[1] - a[1]) * 0.5 + a[1],
                (b[2] - a[2]) * 0.5 + a[2],
            ]
        };
        [
            half(self.open[0], self.close[0]),
            half(self.open[1], self.close[1]),
        ]
    }
}

#[must_use]
pub fn bolt_count(s: &ArcSettings) -> u32 {
    s.bolts.clamp(1, 64) as u32
}

#[must_use]
pub fn bolt_seed(seed: u32, bolt: u32) -> u32 {
    let s0 = mix32(seed ^ 0x6A09_E667);
    if bolt == 0 {
        s0
    } else {
        mix32(bolt.wrapping_mul(0x9E37_79B9) ^ s0)
    }
}

#[must_use]
pub fn part_line(start: Vec3, end: Vec3, motion: Vec3, t: f64, cycle: f32, open: f32) -> [Vec3; 2] {
    let t = if 0.0 < cycle {
        let c = f64::from(cycle);
        t - (t / c).floor() * c
    } else {
        t
    };
    let tc = t as f32;
    let mv = |p: Vec3| {
        [
            motion[0] * tc + p[0],
            motion[1] * tc + p[1],
            motion[2] * tc + p[2],
        ]
    };
    let (mut a, mut b) = (mv(start), mv(end));
    if open != 0.0 {
        let d = [end[0] - start[0], end[1] - start[1], end[2] - start[2]];
        let l = (d[1] * d[1] + d[0] * d[0] + d[2] * d[2]).sqrt();
        if 1e-6 < l {
            let k = open * 0.5 * tc;
            let r = 1.0 / l;
            for c in 0..3 {
                let o = d[c] * r * k;
                a[c] -= o;
                b[c] += o;
            }
        }
    }
    [a, b]
}

pub(crate) fn push(out: &mut Vec<Segment>, seg: Segment) {
    if out.len() < MAX_SEGMENTS {
        out.push(seg);
    }
}

pub(crate) fn stubs(s: &ArcSettings, p: &[V3], l: f64, out: &mut Vec<Segment>) {
    let w = f64::from(s.width);
    let w = if w <= 1e-6 { 1e-6 } else { w };
    let ls = if w * 3.0 <= l * 0.15 {
        w * 3.0
    } else {
        l * 0.15
    };
    let n = p.len();
    for (i, j) in [(0, 1), (n.saturating_sub(1), n.saturating_sub(2))] {
        let (Some(&q), Some(&r)) = (p.get(i), p.get(j)) else {
            continue;
        };
        let d = norm(sub(r, q));
        let e = [ls * d[0] + q[0], ls * d[1] + q[1], ls * d[2] + q[2]];
        push(
            out,
            Segment::new(narrow(q), narrow(e), 1.0, 1.6, SegmentKind::Stub),
        );
    }
}

#[must_use]
pub fn spread_tip(s: &ArcSettings, seed: u32, event: i64, b: Vec3) -> Vec3 {
    let spread = max0(s.spread);
    if spread <= 0.0 {
        return b;
    }
    let p = if s.mode == ArcMode::Crackle {
        let w = f64::from(s.writhe);
        let w = if w <= 0.05 { 0.05 } else { w };
        if 1.0 <= w {
            1.0
        } else {
            w
        }
    } else {
        1.0
    };
    let k = seed ^ 0xE7D5;
    let mut o = [
        writhe_sum(k, event, [9, 1, 17], p),
        writhe_sum(k, event, [10, 2, 18], p),
        writhe_sum(k, event, [11, 3, 19], p),
    ];
    if p < 1.0 {
        let r = 1.0 / (p / (2.0 - p)).sqrt();
        o = o.map(|v| v * r);
    }
    let half = spread * 0.5;
    o = o.map(|v| half * v);
    let ol = len(o);
    if spread < ol {
        let r = spread / ol;
        o = o.map(|v| v * r);
    }
    [
        (f64::from(b[0]) + o[0]) as f32,
        (f64::from(b[1]) + o[1]) as f32,
        (f64::from(b[2]) + o[2]) as f32,
    ]
}

#[allow(clippy::too_many_arguments)]
pub fn channel(
    s: &ArcSettings,
    seed: u32,
    t: &Timing,
    time: f64,
    a: Vec3,
    b: Vec3,
    bolts: Bolts,
    out: &mut Vec<Segment>,
) -> bool {
    out.clear();
    let tip = spread_tip(s, seed, t.event, b);
    match s.mode {
        ArcMode::Crackle => crackle::channel(s, seed, t.event, a, tip, out),
        ArcMode::Steady => {
            steady::channel(s, seed, t.event as i32, time, time - t.at, a, tip, out);
        }
        ArcMode::Strike => {
            let Some(bolt) = bolts(s, seed, t.event as i32) else {
                return false;
            };
            let age = (time - t.at) as f32;
            let drift = s.drift.map(|v| age * v);
            place::place(&bolt, s.detail, f64::from(s.curve), a, tip, drift, out);
        }
        ArcMode::Off => {}
    }
    true
}
