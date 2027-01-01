use super::{bed::Bed, bend::Bend, FilmStrip};
use crate::fx::params::{ParamId, Params, Value};
use crate::fx::registry::EffectMetadata;
use crate::model::{Composition, EffectInstance, EffectValue, Layer, LayerKind};
use crate::time::{layer_time, Rational};

pub const MOST_FRAMES: u32 = 32;

const LONGEST_BLUR: f64 = 4.0;
const EDGE: f32 = 0.05;
const FADE: f32 = 0.2;
const ENDLESS: f64 = 1.0e6;
const ALWAYS: [f64; 2] = [-0.25, 0.25];
const NEAR: f64 = 1e-4;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reel {
    pub base: i32,
    pub at: f32,
    pub open: f32,
    pub close: f32,
    pub low: i32,
    pub count: u32,
    pub now: i32,
    pub first: i32,
    pub last: i32,
    pub step: i32,
    pub plays: bool,
    pub laps: i32,
}

#[must_use]
pub fn whole(frame: f64) -> f64 {
    (frame + 0.5 + 1e-4).floor()
}

fn pull(x: f64) -> f64 {
    let still = x.floor();
    let t = ((x - still - 0.72) / 0.28).clamp(0.0, 1.0);
    still + t * t * (3.0 - 2.0 * t)
}

fn travelled(inst: &EffectInstance, from: f64, t: f64, steps: bool) -> f64 {
    let position = inst.float_at("position", t).unwrap_or(0.0);
    let run = match inst.param("speed") {
        Some(EffectValue::Float(p)) => p.mean_rate(from, t, p.value_at(t)) * (t - from),
        _ => 0.0,
    };
    let run = if steps { pull(run) } else { run };
    let at = position + run;
    if at.is_finite() {
        at.clamp(-ENDLESS, ENDLESS)
    } else {
        0.0
    }
}

struct Host {
    fps: f64,
    drawn: f64,
    start: Rational,
    span: [f64; 2],
    shutter: Option<[f64; 2]>,
}

fn host(inst: &EffectInstance, lt: f64) -> Option<Host> {
    let cx = crate::expression::on_layer(lt)?;
    let comp = cx.document.comp(cx.comp?)?;
    let layer = comp.layers.iter().find(|l| Some(l.id) == cx.layer)?;
    Some(Host {
        fps: comp.frame_rate.fps(),
        drawn: comp.frame_seconds(),
        start: layer.start_offset.0,
        span: span(inst, layer),
        shutter: shutter(comp, layer),
    })
}

fn span(inst: &EffectInstance, layer: &Layer) -> [f64; 2] {
    if let LayerKind::Sequence { clips } = &layer.kind {
        let on = |c: &&crate::sequence::Clip| c.effects.iter().any(|e| e.id == inst.id);
        if let Some(clip) = clips.iter().find(on) {
            return [clip.place_start.to_f64(), clip.place_end().to_f64()];
        }
    }
    let start = layer.start_offset.0.to_f64();
    [layer.in_point, layer.out_point].map(|at| at.0.to_f64() - start)
}

pub(super) fn ends(shutter: Option<[f64; 2]>) -> [f64; 2] {
    shutter.unwrap_or(ALWAYS)
}

pub(super) fn shutter(comp: &Composition, layer: &Layer) -> Option<[f64; 2]> {
    let blur = comp.motion_blur;
    let opens = blur.shutter_phase / 360.0;
    (blur.enabled && layer.switches.motion_blur)
        .then_some([opens, opens + blur.shutter_angle / 360.0])
}

#[must_use]
pub fn run_by(inst: &EffectInstance, row: &str, lt: f64) -> Vec<f64> {
    if !matches!(row, "speed" | "width") {
        return Vec::new();
    }
    let inst = &*crate::comp_graph::time::settled_on_layer(inst, lt);
    if row == "width" {
        return Bed::of(inst, lt).map_or_else(Vec::new, |bed| bed.told());
    }
    let reel = Reel::of(inst, lt, host(inst, lt).map_or(0.0, |h| h.fps));
    let base = f64::from(reel.base);
    [reel.at, reel.open, reel.close]
        .map(|v| base + f64::from(v))
        .to_vec()
}

#[must_use]
pub fn times(inst: &EffectInstance, lt: f64, fps: f64) -> Vec<f64> {
    let fps = if fps.is_finite() { fps.max(1.0) } else { 1.0 };
    let start = host(inst, lt).map_or(Rational::ZERO, |h| h.start);
    let at = (lt + start.to_f64()) * fps;
    let now = whole(at);
    let then = |offset: i32| layer_time((now + f64::from(offset)) / fps, start);
    let reel = Reel::of(inst, lt, fps);
    let between = (at - now).abs() > 1e-3;
    let built = match between || reel.laps != 0 {
        true => reel.offsets(),
        false => reel.other_offsets(),
    };
    built.into_iter().map(then).collect()
}

impl Reel {
    #[must_use]
    pub fn of(inst: &EffectInstance, lt: f64, fps: f64) -> Self {
        let fps = if fps.is_finite() { fps.max(1.0) } else { 1.0 };
        let strip = FilmStrip::at(inst, lt);
        let host = host(inst, lt);
        let start = host.as_ref().map_or(0.0, |h| h.start.to_f64() * fps);
        let now = whole(whole(lt * fps + start) - start).clamp(-ENDLESS, ENDLESS);
        let [first, last] = host.as_ref().map_or([0.0, ENDLESS], |h| {
            let [from, to] = h.span.map(|at| whole(at * fps).clamp(-ENDLESS, ENDLESS));
            [from, (to - 1.0).max(from)]
        });
        let shutter = host.as_ref().and_then(|h| h.shutter);
        let steps = strip.movement == 1;
        let from = first / fps;
        let travel = |t: f64| travelled(inst, from, t, steps);
        let at = travel(lt);
        let drawn = host.as_ref().map_or(1.0 / fps, |h| h.drawn);
        let [open, close] = ends(shutter).map(|off| {
            let moved = travel(lt + off * drawn) - at;
            at + moved.clamp(-LONGEST_BLUR, LONGEST_BLUR)
        });
        let held = Self {
            base: 0,
            at: 0.0,
            open: 0.0,
            close: 0.0,
            low: 0,
            count: 1,
            now: now as i32,
            first: first as i32,
            last: last as i32,
            step: strip.step,
            plays: strip.shows == 1,
            laps: 0,
        };
        if let Some(bed) = Bed::of(inst, lt) {
            return held.on(&bed, [at, open, close]);
        }
        let base = at.floor();
        let [at, open, close] = [at, open, close].map(|v| (v - base) as f32);
        let base = base as i32;
        let laid = Self {
            base,
            at,
            open,
            close,
            ..held
        };
        laid.flat(&strip)
    }

    #[must_use]
    pub fn flat(self, strip: &FilmStrip) -> Self {
        let Self {
            at, open, close, ..
        } = self;
        let [top, bottom] = Bend::of(strip.curl).ends().map(|s| s * strip.view + 0.5);
        let edge = EDGE + (close - open).abs() * FADE;
        let low = (top + at.min(open).min(close) - edge).floor();
        let high = (bottom + at.max(open).max(close) + edge).floor();
        Self {
            low: low as i32,
            count: ((high - low) as u32 + 1).min(MOST_FRAMES),
            ..self
        }
    }

    fn on(self, bed: &Bed, [at, open, close]: [f64; 3]) -> Self {
        let start = bed.start(at).clamp(-ENDLESS, ENDLESS);
        let front = bed.ribbon.front;
        let base = start.floor();
        let ran = [open, close].map(|then| -front * (then - at));
        let seen = bed.window.map(|at| bed.film(at, start - base));
        let soft = (ran[1] - ran[0]).abs() * f64::from(FADE);
        let low = seen[0].min(seen[1]) + ran[0].min(ran[1]).min(0.0) - soft;
        let high = seen[0].max(seen[1]) + ran[0].max(ran[1]).max(0.0) + soft;
        let low = (low + NEAR).floor();
        let count = ((high - NEAR).ceil() - low).clamp(1.0, f64::from(2 * MOST_FRAMES));
        Self {
            base: base as i32,
            at: (start - base) as f32,
            open: (start - base + ran[0]) as f32,
            close: (start - base + ran[1]) as f32,
            low: low as i32,
            count: count as u32,
            laps: bed.laps,
            ..self
        }
    }

    #[must_use]
    pub fn read(p: Params<'_>) -> Self {
        let strip = FilmStrip::read(p);
        let f = |id: ParamId, or: f32| p.float(id, or);
        Self {
            base: f(FilmStrip::DERIVED_BASE, 0.0) as i32,
            at: f(FilmStrip::DERIVED_AT, 0.0),
            open: f(FilmStrip::DERIVED_OPEN, 0.0),
            close: f(FilmStrip::DERIVED_CLOSE, 0.0),
            low: f(FilmStrip::DERIVED_LOW, 0.0) as i32,
            count: (f(FilmStrip::DERIVED_COUNT, 1.0) as u32).clamp(1, 2 * MOST_FRAMES),
            now: f(FilmStrip::DERIVED_NOW, 0.0) as i32,
            first: f(FilmStrip::DERIVED_FIRST, 0.0) as i32,
            last: f(FilmStrip::DERIVED_LAST, 0.0) as i32,
            step: strip.step.clamp(0, 24),
            plays: strip.shows == 1,
            laps: f(FilmStrip::DERIVED_LAPS, 0.0) as i32,
        }
    }

    pub(super) fn push(&self, push: &mut dyn FnMut(ParamId, Value)) {
        let rows = [
            (FilmStrip::DERIVED_BASE, self.base as f32),
            (FilmStrip::DERIVED_AT, self.at),
            (FilmStrip::DERIVED_OPEN, self.open),
            (FilmStrip::DERIVED_CLOSE, self.close),
            (FilmStrip::DERIVED_LOW, self.low as f32),
            (FilmStrip::DERIVED_COUNT, self.count as f32),
            (FilmStrip::DERIVED_NOW, self.now as f32),
            (FilmStrip::DERIVED_FIRST, self.first as f32),
            (FilmStrip::DERIVED_LAST, self.last as f32),
            (FilmStrip::DERIVED_LAPS, self.laps as f32),
        ];
        for (id, v) in rows {
            push(id, Value::Float(v));
        }
    }

    #[must_use]
    pub fn offset(&self, n: u32) -> i32 {
        self.shown(i64::from(self.base) + i64::from(self.low) + i64::from(n))
    }

    #[must_use]
    pub fn shown(&self, film: i64) -> i32 {
        let film = match self.laps {
            0 => film,
            laps if laps < 0 => film.rem_euclid(i64::from(MOST_FRAMES)),
            laps => film.rem_euclid(i64::from(laps)) % i64::from(MOST_FRAMES),
        };
        let from = if self.plays { self.now } else { self.first };
        let shown = i64::from(from) + film * i64::from(self.step);
        let [first, last] = [self.first, self.last.max(self.first)].map(i64::from);
        (shown.clamp(first, last) - i64::from(self.now)) as i32
    }

    #[must_use]
    pub fn offsets(&self) -> Vec<i32> {
        let mut all: Vec<i32> = (0..self.count).map(|n| self.offset(n)).collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    #[must_use]
    pub fn other_offsets(&self) -> Vec<i32> {
        let mut others = self.offsets();
        others.retain(|&o| o != 0);
        others
    }
}
