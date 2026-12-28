use crate::fx::params::Params;
use crate::fx::registry::EffectMetadata;
use crate::group::retime::{GroupClocks, Moment, On};
use crate::model::{Composition, EffectInstance, EffectValue, LayerKind};
use uuid::Uuid;

pub const OPTIONS: &[&str] = &[
    "Current time",
    "Play once",
    "Loop",
    "Stretch",
    "Random still",
    "Random loop",
    "Freeze frame",
];

pub const FREEZE: u32 = 6;

pub const MAX_FRAMES: usize = 32;

#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub layer: Uuid,
    pub times: Vec<f64>,
    pub now: f64,
    pub on: Option<On>,
    pub rate: f32,
}

impl Plan {
    pub fn others(&self) -> impl Iterator<Item = Moment> + '_ {
        let (now, on) = (self.now.to_bits(), self.on);
        self.times
            .iter()
            .filter(move |at| at.to_bits() != now)
            .map(move |&time| Moment { time, on })
    }
}

#[must_use]
pub fn planned(
    e: &EffectInstance,
    comp: &Composition,
    clocks: &GroupClocks<'_>,
    (t, frame): (f64, f64),
    lt: f64,
) -> Option<Plan> {
    let e = &*crate::comp_graph::time::settled_on_layer(e, lt);
    let choice = |id: &str| match e.param(id) {
        Some(EffectValue::Choice(v)) => *v,
        _ => 0,
    };
    let sprites = choice("particle_shape") == super::rows_flakes::SPRITE;
    if !sprites || choice("sprite_shape") != 0 {
        return None;
    }
    let layer = e.layer_ref("sprite_layer")?;
    let sprite = comp
        .layers
        .iter()
        .find(|l| l.id == layer && !crate::grade::groups::holds(l, e.id))?;
    if matches!(sprite.kind, LayerKind::Model { .. }) {
        return None;
    }
    let (t, on) = (clocks.comp_time(layer, t), clocks.on(layer, frame));
    let rate = match choice("sprite_time") {
        FREEZE => comp.frame_rate,
        _ => comp.drawn_rate(),
    };
    let fps = rate.fps().max(1.0);
    let dt = 1.0 / fps;
    let (start, end) = (sprite.in_point.0.to_f64(), sprite.out_point.0.to_f64());
    let frames = ((end - start) / dt).round().max(1.0) as usize;
    let at = |j: usize| start + j as f64 * dt;
    let one = |times: Vec<f64>| Plan {
        layer,
        times,
        now: t,
        on,
        rate: 0.0,
    };
    let number = |id: &str, or: f32| {
        e.float_at(id, lt)
            .filter(|v| v.is_finite())
            .map_or(or, |v| v as f32)
    };
    let wanted = match choice("sprite_time") {
        0 if t >= start && t < end => return Some(one(vec![t])),
        0 => return Some(one(vec![at(if t < start { 0 } else { frames - 1 })])),
        FREEZE => {
            let j = number("sprite_frame", 0.0).round().max(0.0) as usize;
            return Some(one(vec![at(j.min(frames - 1))]));
        }
        1 | 2 => {
            let mut p = super::Particulate::read(Params::EMPTY);
            p.particle.life = number("particle_life", p.physical_particle.particle_life);
            p.particle.life_jitter = number(
                "particle_life_jitter",
                p.physical_particle.particle_life_jitter,
            );
            let sparks = ["trail_grain_life", "event_life", "event_2_life"]
                .iter()
                .map(|id| (f64::from(number(id, 0.0)) / dt).ceil() as i64 + 1)
                .max()
                .unwrap_or(0);
            frames.min(p.window_frames(dt).max(sparks).max(1) as usize)
        }
        _ => frames,
    };
    let made = wanted.min(MAX_FRAMES);
    Some(Plan {
        layer,
        times: (0..made)
            .map(|k| at(k.saturating_mul(wanted) / made))
            .collect(),
        now: t,
        on,
        rate: (fps / wanted as f64) as f32,
    })
}
