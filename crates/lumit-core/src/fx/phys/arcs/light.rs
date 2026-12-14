use super::timing::{timing, Timing};
use super::{
    bolt_count, bolt_seed, channel, ArcMode, ArcSettings, Bolts, Ends, Segment, SegmentKind,
    MAX_SEGMENTS,
};
use std::f32::consts::PI;

use crate::fx::phys::blackbody;
use crate::fx::phys::twin::Vec3;

pub const STAMPS: u32 = 4096;
pub const MAX_JOBS: usize = 1 << 21;

const STUB_COLOUR: [f32; 3] = [1.432_280_8, 0.739_241_7, 2.310_130_4];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Job {
    pub p0: Vec3,
    pub p1: Vec3,
    pub shutter: f32,
    pub rgb: [f32; 3],
    pub diameter: f32,
    pub intensity: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub core: [f32; 3],
    pub sheath: [f32; 3],
    pub power: f32,
    pub sheath_scale: f32,
    pub sheath_light: f32,
}

pub type Project<'a> = &'a dyn Fn(Vec3, f64) -> ([f32; 2], f32);

pub struct Shot<'a> {
    pub ends: Ends,
    pub shutter: [f64; 2],
    pub frame: [f64; 2],
    pub exposure: f64,
    pub focal_px: f32,
    pub project: Option<Project<'a>>,
    pub bolts: Bolts<'a>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SparkTrace {
    pub nodes: Vec<[f32; 4]>,
    pub length: f32,
}

fn luma(c: [f32; 3]) -> f32 {
    (c[1] * 0.7152 + c[0] * 0.2126) + c[2] * 0.0722
}

#[must_use]
pub fn palette(s: &ArcSettings) -> Palette {
    let table = blackbody::table_between(s.neutral_kelvin, s.temperature, s.temperature + 1.0, 2);
    let c = table.first().copied().unwrap_or([0.0; 3]);
    let l = luma(c);
    let inv = 1.0 / if 1e-12 < l { l } else { 1e-12 };
    let sl = luma(s.color);
    let sheath = if 1e-6 < sl {
        let k = 1.0 / sl;
        s.color.map(|v| k * v)
    } else {
        [1.0; 3]
    };
    Palette {
        core: c.map(|v| v * inv),
        sheath,
        power: s.ev.exp2() * 30000.0,
        sheath_scale: if 1.0 < s.sheath { s.sheath } else { 1.0 },
        sheath_light: if 0.0 < s.sheath_light {
            s.sheath_light
        } else {
            0.0
        },
    }
}

#[must_use]
pub fn exposure(ev: f32, f_stop: f32, iso: f32, splat_gain: f32) -> f64 {
    let iso = f64::from(iso);
    let gain = f64::from(splat_gain);
    let f = f64::from(f_stop);
    (-3.0 - f64::from(ev)).exp2() * (((f * 50.0) * f) / if 1.0 < iso { iso } else { 1.0 })
        / if 1.0 < gain { gain } else { 1.0 }
}

fn strength(s: &ArcSettings, t: &Timing, g: &Segment) -> f64 {
    if s.mode == ArcMode::Strike {
        let mut i = if g.kind == SegmentKind::Branch {
            f64::from(s.branch_light) * t.first_light * f64::from(g.bright)
        } else {
            t.light
        };
        if t.lead < 1.0 && g.lead <= t.lead {
            let e = (f64::from(-(t.lead - g.lead)) / 0.06).exp();
            i += (e * 2.75 + 0.25) * f64::from(t.lead_light);
        }
        i
    } else {
        let mut b = g.bright;
        if g.kind == SegmentKind::Branch {
            b *= s.branch_light;
        }
        f64::from(b) * t.light
    }
}

pub fn emit(
    s: &ArcSettings,
    pal: &Palette,
    t: &Timing,
    segs: &[Segment],
    shutter: f32,
    scale: f64,
    jobs: &mut Vec<Job>,
) {
    for g in segs {
        let i = strength(s, t, g);
        if i * scale <= 0.0 || (i * scale).is_nan() {
            continue;
        }
        let d = [g.p1[0] - g.p0[0], g.p1[1] - g.p0[1], g.p1[2] - g.p0[2]];
        let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        if l <= 0.0 || l.is_nan() || MAX_JOBS <= jobs.len() {
            continue;
        }
        let w = g.width * s.width;
        let w = if w <= 1e-6 { 1e-6 } else { w };
        let e = (pal.power * 4.0 * l) / (w * PI);
        let colour = if g.kind == SegmentKind::Stub {
            STUB_COLOUR
        } else {
            pal.core
        };
        let intensity = (i * scale) as f32;
        jobs.push(Job {
            p0: g.p0,
            p1: g.p1,
            shutter,
            rgb: colour.map(|c| e * c),
            diameter: w,
            intensity,
        });
        if 0.0 < pal.sheath_light && g.kind != SegmentKind::Stub && jobs.len() < MAX_JOBS {
            let ds = w * pal.sheath_scale;
            let e = (pal.sheath_light * pal.power * (w / ds) * 4.0 * l) / (ds * PI);
            jobs.push(Job {
                p0: g.p0,
                p1: g.p1,
                shutter,
                rgb: pal.sheath.map(|c| c * e),
                diameter: ds,
                intensity,
            });
        }
    }
}

fn sample_count(
    s: &ArcSettings,
    seed: u32,
    shot: &Shot,
    instants: [f64; 3],
    blur: f64,
) -> Option<u32> {
    let s0 = bolt_seed(seed, 0);
    let mut min_depth = 1e30f64;
    let mut max_disp = 0.0f64;
    let mut prev: Vec<Segment> = Vec::new();
    let mut cur: Vec<Segment> = Vec::new();
    for (k, &t) in instants.iter().enumerate() {
        let tim = timing(s, s0, t, t);
        if tim.event < 0 {
            continue;
        }
        let [a, b] = shot.ends.at(t);
        if !channel(s, s0, &tim, t, a, b, shot.bolts, &mut cur) {
            return None;
        }
        if let (Some(project), Some(&tp), true) = (
            shot.project,
            instants.get(k.wrapping_sub(1)),
            0 < k && prev.len() == cur.len(),
        ) {
            for (p, q) in prev.iter().zip(&cur).step_by(4) {
                let (xy0, _) = project(p.p0, tp);
                let (xy1, depth) = project(q.p0, t);
                let depth = f64::from(depth);
                min_depth = if min_depth <= depth { min_depth } else { depth };
                let disp = f64::from(xy1[0] - xy0[0]).hypot(f64::from(xy1[1] - xy0[1])) as f32;
                let disp = f64::from(disp);
                max_disp = if disp <= max_disp { max_disp } else { disp };
            }
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    let px = if 1e29 <= min_depth {
        1.0
    } else {
        f64::from(shot.focal_px * s.width) / min_depth
    };
    let step = px * 0.7;
    let step = if step <= 0.75 { 0.75 } else { step };
    let n = ((max_disp + max_disp) / step).ceil() as i32;
    let lo = if s.mode == ArcMode::Steady { 4 } else { 2 };
    let mut count = lo.max(n.min(96));
    if s.mode == ArcMode::Steady && 0.0 < s.mains_hum {
        let m = ((blur + blur) * f64::from(s.mains_hum) * 6.0).ceil() as i32;
        count = count.max(m.min(192));
    }
    Some(count.max(1) as u32)
}

#[must_use]
pub fn frame(s: &ArcSettings, seed: u32, shot: &Shot) -> Option<Vec<Job>> {
    let mut jobs = Vec::new();
    if s.mode == ArcMode::Off {
        return Some(jobs);
    }
    let [open, close] = shot.shutter;
    let dt = close - open;
    let dt = if dt <= 0.0 { 0.0 } else { dt };
    let tm = (open + close) * 0.5;
    let blur = f64::from(if s.blur <= 0.0 { 0.0 } else { s.blur }) * dt;
    let first = tm - blur * 0.5;
    let fi = shot.frame[1] - shot.frame[0];
    let fi = if fi <= 0.0 { 0.0 } else { fi };
    let w0 = if fi * 0.5 <= dt { dt } else { fi * 0.5 };
    let samples = if 0.0 < blur {
        sample_count(s, seed, shot, [first, tm, first + blur], blur)?
    } else {
        1
    };
    let pal = palette(s);
    let weight = if blur <= 0.0 {
        if w0 <= dt {
            1.0
        } else {
            dt / w0
        }
    } else {
        dt / blur
    };
    let scale = weight * shot.exposure;
    let bolts = bolt_count(s);
    let mut segs = Vec::new();
    for i in 0..bolts.saturating_mul(samples) {
        if MAX_JOBS <= jobs.len() {
            break;
        }
        let (b, j) = (i % bolts, i / bolts);
        let sb = bolt_seed(seed, b);
        let (lo, hi, tc) = if blur <= 0.0 {
            (tm - w0 * 0.5, w0 * 0.5 + tm, tm)
        } else {
            let n = f64::from(samples);
            let lo = (f64::from(j) * blur) / n + first;
            let hi = (f64::from(j + 1) * blur) / n + first;
            (lo, hi, (hi + lo) * 0.5)
        };
        if hi <= lo || lo.is_nan() || hi.is_nan() {
            continue;
        }
        let t = timing(s, sb, lo, hi);
        if !t.active {
            continue;
        }
        let [a, e] = shot.ends.at(tc);
        if !channel(s, sb, &t, tc, a, e, shot.bolts, &mut segs) {
            return None;
        }
        let f = if 0.0 < dt {
            let f = (tc - open) / dt;
            let f = if f <= 0.0 { 0.0 } else { f };
            (if 1.0 <= f { 1.0 } else { f }) as f32
        } else {
            0.5
        };
        emit(s, &pal, &t, &segs, f, scale, &mut jobs);
    }
    Some(jobs)
}

#[must_use]
pub fn spark_trace(
    s: &ArcSettings,
    seed: u32,
    ends: &Ends,
    window: [f64; 2],
    source: Bolts,
) -> Option<SparkTrace> {
    let [ta, tb] = window;
    if tb <= ta || s.mode == ArcMode::Off {
        return None;
    }
    let [a, b] = ends.middle();
    let bolts = bolt_count(s);
    let mut nodes: Vec<[f32; 4]> = Vec::new();
    let mut run = 0.0f32;
    let mut total = 0.0f64;
    let mut segs = Vec::new();
    for bi in 0..bolts {
        let sb = bolt_seed(seed, bi);
        let t = timing(s, sb, ta, tb);
        if !t.active {
            continue;
        }
        let mut w = t.light / (tb - ta);
        if s.mode == ArcMode::Strike {
            w = (f64::from(t.lead_light) / (tb - ta) + w) / 0.05;
            w = if 1.0 <= w { 1.0 } else { w };
        } else if w <= 0.0 {
            w = 0.0;
        }
        if w <= 0.0 || w.is_nan() {
            continue;
        }
        total += w / f64::from(bolts);
        if !channel(s, sb, &t, (ta + tb) * 0.5, a, b, source, &mut segs) {
            continue;
        }
        let mut first = true;
        for g in segs.iter().filter(|g| g.kind == SegmentKind::Main) {
            if s.mode == ArcMode::Strike && t.lead < 1.0 && t.lead < g.lead {
                continue;
            }
            if MAX_SEGMENTS <= nodes.len() {
                break;
            }
            if first {
                nodes.push([g.p0[0], g.p0[1], g.p0[2], run]);
                first = false;
            }
            let d = [g.p1[0] - g.p0[0], g.p1[1] - g.p0[1], g.p1[2] - g.p0[2]];
            run += (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            nodes.push([g.p1[0], g.p1[1], g.p1[2], run]);
        }
    }
    if total <= 0.0 || nodes.len() < 2 || run <= 0.0 {
        return None;
    }
    Some(SparkTrace { nodes, length: run })
}
