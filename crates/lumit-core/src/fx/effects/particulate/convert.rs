use super::rows_classic_emitter::ClassicEmitter;
use super::rows_classic_motion::ClassicMotion;
use super::rows_classic_particle::ClassicParticle;
use super::rows_classic_render::ClassicRender;
use crate::anim::{Animation, Keyframe, Property, SideInterp};
use crate::fx::builtins::{default_param_value, schema};
use crate::fx::enabled::param_enabled;
use crate::fx::schema::ParamKind;
use crate::model::{EffectInstance, EffectParam, EffectValue};
use serde_json::json;

pub const KEY: &str = "classic";
const REACH: f64 = 2.0;
const SWIRL: f64 = 2.0;
const BRIGHTNESS: f64 = -3.0;
const PRESET_STREAK_RATE: f64 = 30.0;
const PX_PER_METRE: f64 = 600.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Law {
    Add(f64),
    Times(f64),
    Ground,
    Weight,
    Jitter,
    Spread,
    AtLeast(f64),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Rule {
    Rename(&'static str),
    Map(&'static str, Law),
    Own,
}

use Rule::{Map, Own, Rename};

pub const ROWS: &[(&str, Rule)] = &[
    ("simulate", Own),
    ("sub_steps", Own),
    ("shape", Own),
    ("position_x", Rename("emitter_position_x")),
    ("position_y", Rename("emitter_position_y")),
    ("position_z", Rename("emitter_position_z")),
    ("width", Own),
    ("height", Own),
    ("depth", Own),
    ("emitter_angle", Rename("emitter_turn")),
    ("emitter_layer", Rename("physical_emitter_layer")),
    ("density_layer", Own),
    ("density_layer_placement", Rename("density_placement")),
    ("emit_rate", Rename("physical_rate")),
    ("direction", Map("emitter_direction", Law::Add(90.0))),
    ("direction_z", Map("emitter_tilt", Law::Times(-1.0))),
    ("spread", Map("launch_spread", Law::Spread)),
    ("spread_z", Own),
    ("initial_speed", Rename("particle_speed")),
    ("speed_jitter", Map("particle_speed_jitter", Law::Jitter)),
    ("burst", Rename("burst_mode")),
    ("burst_count", Rename("emit_burst_count")),
    ("burst_interval", Rename("emit_burst_interval")),
    ("trigger", Rename("emit_trigger")),
    ("life", Rename("particle_life")),
    ("life_jitter", Map("particle_life_jitter", Law::Jitter)),
    ("size", Rename("particle_size")),
    ("size_jitter", Map("particle_size_jitter", Law::Jitter)),
    ("opacity_over_life", Rename("life_opacity")),
    ("field_x", Own),
    ("field_y", Own),
    ("field_z", Own),
    ("field_radius", Own),
    ("attractor", Own),
    ("vortex", Own),
    ("vortex_axis", Own),
    ("sphere", Own),
    (
        "gravity",
        Map("motion_gravity", Law::Times(100.0 / (9.81 * PX_PER_METRE))),
    ),
    ("wind_x", Own),
    ("wind_y", Own),
    ("wind_z", Own),
    ("drag", Map("weight", Law::Weight)),
    ("turbulence_amount", Rename("turbulence")),
    ("turbulence_scale", Rename("turbulence_size")),
    ("turbulence_speed", Rename("turbulence_evolve")),
    ("edge", Rename("physical_edge")),
    ("edge_margin", Rename("physical_edge_margin")),
    ("collide_with", Rename("physical_collide_with")),
    ("collide_all", Rename("physical_collide_all")),
    ("ground", Rename("floor_on")),
    ("ground_height", Map("floor_height", Law::Ground)),
    ("on_contact", Rename("physical_on_contact")),
    ("bounciness", Rename("floor_bounce")),
    ("friction", Rename("floor_friction")),
    ("separation", Rename("physical_separation")),
    ("alignment", Rename("physical_alignment")),
    ("cohesion", Rename("physical_cohesion")),
    ("flock_radius", Rename("physical_flock_radius")),
    ("sparks", Own),
    ("sparks_from", Own),
    ("spark_speed", Rename("event_speed")),
    ("spark_inherit", Rename("event_inherit")),
    ("spark_life", Own),
    ("spark_size", Rename("event_size")),
    ("mode", Own),
    ("feather", Rename("particle_feather")),
    ("streak_length", Own),
    (
        "max_particles",
        Map("physical_max_particles", Law::AtLeast(1000.0)),
    ),
];

const KEEP: &[&str] = &[
    "in_scene",
    super::rows::STAY_BEHIND,
    "seed",
    "composite_on_original",
    "mix",
    "bake",
    "cancel",
    "blend",
    "matte",
    "matte_invert",
    "matte_channel",
    "grid_columns",
    "grid_rows",
    "grid_planes",
    "grid_spacing_x",
    "grid_spacing_y",
    "grid_spacing_z",
];

enum Set {
    F(f64),
    B(bool),
    White,
}

const SET: &[(&str, Set)] = &[
    ("early_stir", Set::F(0.0)),
    ("fade_in_time", Set::F(0.0)),
    ("fade_out_time", Set::F(0.0)),
    ("own_fade", Set::B(false)),
    ("birth_colour", Set::White),
    ("second_colour", Set::White),
    ("third_colour", Set::White),
    ("death_colour", Set::White),
    ("floor_bounce_jitter", Set::F(0.0)),
    ("floor_roughness", Set::F(0.0)),
    ("shatter", Set::F(0.0)),
    ("white_hot", Set::F(0.0)),
    ("glow", Set::F(0.0)),
];

const SLOTS: [[&str; 4]; 3] = [
    [
        "force_kind",
        "force_strength",
        "force_direction",
        "force_tilt",
    ],
    [
        "force_2_kind",
        "force_2_strength",
        "force_2_direction",
        "force_2_tilt",
    ],
    [
        "force_3_kind",
        "force_3_strength",
        "force_3_direction",
        "force_3_tilt",
    ],
];

#[must_use]
pub fn rule(id: &str) -> Option<Rule> {
    ROWS.iter().find(|(old, _)| *old == id).map(|(_, r)| *r)
}

fn classic(id: &str) -> bool {
    ["simulate", "sub_steps"].contains(&id)
        || [
            &ClassicEmitter::ROWS[..],
            &ClassicParticle::ROWS[..],
            &ClassicMotion::ROWS[..],
            &ClassicRender::ROWS[..],
        ]
        .iter()
        .any(|rows| rows.iter().any(|r| r.id == id))
}

struct Cx {
    half_height: f64,
    speed: f64,
    life: f64,
}

impl Law {
    fn at(self, v: f64, cx: &Cx) -> f64 {
        match self {
            Law::Add(c) => v + c,
            Law::Times(k) => v * k,
            Law::Ground => cx.half_height - v,
            Law::AtLeast(m) => v.max(m),
            Law::Weight => weight_for(v, cx.speed, cx.life),
            Law::Spread => (v * std::f64::consts::FRAC_1_SQRT_2).min(180.0),
            Law::Jitter => 100.0 * (1.0 + (v / 100.0).powi(2) / 3.0).ln().sqrt(),
        }
    }

    fn wrap(self, x: &str, cx: &Cx) -> Option<String> {
        let x = x.trim().trim_end_matches(';');
        if x.contains([';', '\n']) || x.contains("//") {
            return None;
        }
        Some(match self {
            Law::Add(c) => format!("({x}) + {c}"),
            Law::Times(k) => format!("({x}) * {k}"),
            Law::Ground => format!("{} - ({x})", cx.half_height),
            Law::AtLeast(m) => format!("Math.max({x}, {m})"),
            Law::Spread => format!("Math.min(({x}) * Math.SQRT1_2, 180)"),
            Law::Jitter => format!("100 * Math.sqrt(Math.log(1 + Math.pow(({x}) / 100, 2) / 3))"),
            Law::Weight => return None,
        })
    }
}

fn drag_rate(weight: f64, speed: f64) -> f64 {
    let (d, rho, air) = (0.25e-3, 7000.0, 1.2);
    let heavier = 10f64.powf(weight * 0.06);
    let scale = (rho * d * d / 0.000324 / (heavier * 1e-4)).clamp(1e-4, 1e4);
    let re = (d * speed * air / 1.81e-5).max(1e-4);
    let cd = 24.0 / re * (re.powf(0.687) * 0.15 + 1.0) + 0.42 / (42500.0 * re.powf(-1.16) + 1.0);
    speed * cd * air * 0.75 / (d * rho) * scale
}

fn travel(weight: f64, speed: f64, life: f64) -> f64 {
    let dt = life / 64.0;
    let (mut v, mut x) = (speed, 0.0);
    for _ in 0..64 {
        let k = drag_rate(weight, v).max(1e-9);
        let decay = (-k * dt).exp();
        x += v * (1.0 - decay) / k;
        v *= decay;
    }
    x
}

fn weight_for(drag: f64, speed: f64, life: f64) -> f64 {
    let (speed, life) = (speed.max(1e-3), life.max(0.04));
    let drag = drag.max(0.0);
    let goal = if drag * life > 1e-6 {
        speed * (1.0 - (-drag * life).exp()) / drag
    } else {
        speed * life
    };
    if goal.is_nan() || goal >= travel(100.0, speed, life) {
        return 100.0;
    }
    let (mut lo, mut hi) = (0.0, 100.0);
    if goal <= travel(lo, speed, life) {
        return 0.0;
    }
    for _ in 0..40 {
        let mid = 0.5 * (lo + hi);
        if travel(mid, speed, life) < goal {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

fn breeze_for(wind: f64, drag: f64, weight: f64) -> f64 {
    let goal = wind * drag;
    let pushed = |a: f64| a * drag_rate(weight, a.max(1e-6));
    if goal.is_nan() || goal <= 0.0 {
        return 0.0;
    }
    let (mut lo, mut hi) = (0.0, wind);
    for _ in 0..60 {
        if pushed(hi) >= goal {
            break;
        }
        hi *= 2.0;
    }
    for _ in 0..48 {
        let mid = 0.5 * (lo + hi);
        if pushed(mid) < goal {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

struct Got {
    prop: Property,
    exact: bool,
    expr: bool,
}

fn slope(g: &dyn Fn(f64) -> f64, a: f64, b: f64) -> f64 {
    if (b - a).abs() > 1e-9 {
        (g(b) - g(a)) / (b - a)
    } else {
        let h = 1e-3 * a.abs().max(1.0);
        (g(a + h) - g(a - h)) / (2.0 * h)
    }
}

fn scaled(side: &SideInterp, k: f64) -> SideInterp {
    match side {
        SideInterp::Bezier { speed, influence } => SideInterp::Bezier {
            speed: speed * k,
            influence: *influence,
        },
        SideInterp::Auto {
            clamped,
            speed,
            influence,
        } => SideInterp::Auto {
            clamped: *clamped,
            speed: speed * k,
            influence: *influence,
        },
        other => *other,
    }
}

fn derive(from: &[&Property], f: &dyn Fn(&[f64]) -> f64, affine: bool) -> Got {
    let at = |t: f64| from.iter().map(|p| p.value_at(t)).collect::<Vec<_>>();
    let fixed = |v| Got {
        prop: Property::fixed(v),
        exact: true,
        expr: false,
    };
    if let Some(p) = from
        .iter()
        .find(|p| matches!(p.animation, Animation::Expression(_)))
    {
        let prop = if from.len() == 1 {
            (*p).clone()
        } else {
            Property::fixed(f(&at(0.0)))
        };
        return Got {
            prop,
            exact: false,
            expr: true,
        };
    }
    let keyed: Vec<(usize, &Vec<Keyframe>)> = (from.iter().enumerate())
        .filter_map(|(i, p)| match &p.animation {
            Animation::Keyframed(k) => Some((i, k)),
            _ => None,
        })
        .collect();
    let (i, keys) = match keyed.as_slice() {
        [] => return fixed(f(&at(0.0))),
        [(i, keys)] => (*i, *keys),
        _ => {
            let mut times: Vec<_> = keyed
                .iter()
                .flat_map(|(_, k)| k.iter().map(|k| k.time))
                .collect();
            times.sort();
            times.dedup();
            let keys = (times.into_iter())
                .map(|time| Keyframe {
                    time,
                    value: f(&at(time.to_f64())),
                    interp_in: SideInterp::Linear,
                    interp_out: SideInterp::Linear,
                })
                .collect();
            return Got {
                prop: Property {
                    animation: Animation::Keyframed(keys),
                    extra: serde_json::Map::new(),
                },
                exact: false,
                expr: false,
            };
        }
    };
    let rest = at(0.0);
    let g = |v: f64| {
        let mut vals = rest.clone();
        if let Some(slot) = vals.get_mut(i) {
            *slot = v;
        }
        f(&vals)
    };
    let out = (keys.iter().enumerate())
        .map(|(n, k)| {
            let near = |m: Option<usize>| m.and_then(|m| keys.get(m)).map_or(k.value, |o| o.value);
            Keyframe {
                time: k.time,
                value: g(k.value),
                interp_in: scaled(&k.interp_in, slope(&g, k.value, near(n.checked_sub(1)))),
                interp_out: scaled(&k.interp_out, slope(&g, k.value, near(Some(n + 1)))),
            }
        })
        .collect();
    Got {
        prop: Property {
            animation: Animation::Keyframed(out),
            extra: from.get(i).map(|p| p.extra.clone()).unwrap_or_default(),
        },
        exact: affine,
        expr: false,
    }
}

#[derive(Default)]
struct Notes {
    lost: Vec<&'static str>,
    approx: Vec<&'static str>,
    expressions: Vec<&'static str>,
}

impl Notes {
    fn took(&mut self, id: &'static str, got: &Got) {
        if got.expr {
            self.expressions.push(id);
        } else if !got.exact {
            self.approx.push(id);
        }
    }
}

fn put(e: &mut EffectInstance, param: EffectParam) {
    match e.params.iter_mut().find(|p| p.id == param.id) {
        Some(p) => *p = param,
        None => e.params.push(param),
    }
}

fn set(e: &mut EffectInstance, id: &str, value: EffectValue) {
    put(e, EffectParam::new(id, value));
}

fn used(p: &Property) -> bool {
    !matches!(p.animation, Animation::Static(v) if v == 0.0)
}

#[must_use]
pub fn is_physical(e: &EffectInstance) -> bool {
    e.effect.match_name == "particulate" && e.effect.version >= 2
}

#[must_use]
pub fn will_convert(e: &EffectInstance) -> bool {
    e.effect.match_name == "particulate"
        && (e.effect.version < 2 && !matches!(e.param("engine"), Some(EffectValue::Choice(1)))
            || e.effect.version == 2 && matches!(e.param("engine"), Some(EffectValue::Choice(0))))
}

pub fn to_physical(e: &mut EffectInstance, comp_height: f64) {
    to_physical_at(e, comp_height, None);
}

pub(crate) fn to_physical_at(
    e: &mut EffectInstance,
    comp_height: f64,
    rate: Option<crate::time::FrameRate>,
) {
    let convert = will_convert(e);
    e.params.retain(|p| p.id != "engine");
    e.effect.version = e.effect.version.max(2);
    if !convert {
        return;
    }
    let mut b = e.clone();
    b.effect.version = 1;
    if let Some(s) = schema("particulate") {
        for p in s
            .params
            .iter()
            .filter(|p| !classic(p.id) && !KEEP.contains(&p.id))
        {
            if !matches!(p.kind, ParamKind::Seed) {
                if let Some(v) = default_param_value(&p.kind) {
                    set(e, p.id, v);
                }
            }
        }
    }
    let speed = b.float_at("initial_speed", 0.0).unwrap_or(0.0) / PX_PER_METRE;
    let cx = Cx {
        half_height: comp_height * 0.5,
        speed,
        life: b.float_at("life", 0.0).unwrap_or(1.0),
    };
    let mut n = Notes::default();
    for &(old, rule) in ROWS {
        let Some(src) = b.params.iter().find(|p| p.id == old) else {
            continue;
        };
        let on = param_enabled(&b, old);
        match (rule, &src.value) {
            (Rename(new), _) if on => put(
                e,
                EffectParam {
                    id: new.to_owned(),
                    ..src.clone()
                },
            ),
            (Map(new, law), EffectValue::Float(p)) if on => {
                let mut got = derive(
                    &[p],
                    &|v| law.at(v.first().copied().unwrap_or(0.0), &cx),
                    !matches!(law, Law::Weight | Law::Jitter | Law::Spread),
                );
                if let Animation::Expression(x) = &p.animation {
                    if let Some(wrapped) = law.wrap(x, &cx) {
                        got.prop.animation = Animation::Expression(wrapped);
                        got.expr = false;
                        got.exact = true;
                    }
                }
                n.took(old, &got);
                set(e, new, EffectValue::Float(got.prop));
            }
            _ => {}
        }
    }
    own(
        e,
        &b,
        &mut n,
        &cx,
        rate.map_or(PRESET_STREAK_RATE, crate::time::FrameRate::fps),
    );
    for (id, v) in SET {
        let value = match v {
            Set::F(x) => EffectValue::Float(Property::fixed(*x)),
            Set::B(x) => EffectValue::Bool(*x),
            Set::White => EffectValue::Colour([1.0; 4].map(Property::fixed)),
        };
        set(e, id, value);
    }
    let made = blake3::hash(&serde_json::to_vec(&e.params).unwrap_or_default());
    let rows = serde_json::to_value(&b.params).unwrap_or_default();
    e.extra.insert(
        KEY.to_owned(),
        json!({
            "converter": 2,
            "half_height": cx.half_height,
            "rows": rows,
            "lost": n.lost,
            "approx": n.approx,
            "expressions": n.expressions,
            "made": made.to_hex().as_str(),
        }),
    );
}

fn own(e: &mut EffectInstance, b: &EffectInstance, n: &mut Notes, cx: &Cx, fps: f64) {
    let zero = Property::fixed(0.0);
    let on = |id: &str| param_enabled(b, id);
    let p = |id: &str| match b.param(id) {
        Some(EffectValue::Float(p)) => p,
        _ => &zero,
    };
    let pick = |id: &str| match b.param(id) {
        Some(EffectValue::Choice(c)) => *c,
        _ => 0,
    };
    let still = |id: &str| p(id).value_at(0.0);
    let write = |e: &mut EffectInstance, n: &mut Notes, note: &'static str, to: &str, got: Got| {
        n.took(note, &got);
        set(e, to, EffectValue::Float(got.prop));
    };
    let choose = |e: &mut EffectInstance, id: &str, v: u32| set(e, id, EffectValue::Choice(v));
    let fixed = |e: &mut EffectInstance, id: &str, v: f64| {
        set(e, id, EffectValue::Float(Property::fixed(v)))
    };

    let (w, h, d) = (p("width"), p("height"), p("depth"));
    let first = |v: &[f64]| v.first().copied().unwrap_or(0.0);
    let most = |v: &[f64]| v.iter().copied().fold(0.0, f64::max);
    let share = |k: usize| {
        move |v: &[f64]| {
            let m = most(v);
            if m > 0.0 {
                100.0 * v.get(k).copied().unwrap_or(0.0) / m
            } else {
                100.0
            }
        }
    };
    let aimed = still("spread") < 360.0;
    match pick("shape") {
        1 => {
            choose(e, "emitter_shape", 2);
            write(e, n, "width", "emitter_size", derive(&[w], &first, true));
            fixed(e, "box_width", 100.0);
            fixed(e, "box_height", 0.0);
            fixed(e, "box_depth", 0.0);
        }
        shape @ (2 | 5) => {
            choose(e, "emitter_shape", 1);
            let half = |v: &[f64]| most(v) * 0.5;
            write(e, n, "width", "emitter_size", derive(&[w, h], &half, false));
            write(
                e,
                n,
                "width",
                "ellipse_width",
                derive(&[w, h], &share(0), false),
            );
            write(
                e,
                n,
                "height",
                "ellipse_height",
                derive(&[w, h], &share(1), false),
            );
            write(e, n, "depth", "emitter_depth", derive(&[d], &first, true));
            set(e, "emitter_filled", EffectValue::Bool(shape == 2));
            fixed(e, "emitter_tilt", 90.0);
            if aimed {
                n.approx.push("direction");
            }
        }
        shape @ (3 | 6 | 7) => {
            choose(e, "emitter_shape", 2);
            write(
                e,
                n,
                "width",
                "emitter_size",
                derive(&[w, h, d], &most, false),
            );
            for (k, row) in ["box_width", "box_height", "box_depth"]
                .into_iter()
                .enumerate()
            {
                write(e, n, "height", row, derive(&[w, h, d], &share(k), false));
            }
            set(e, "box_outline", EffectValue::Bool(shape == 6));
        }
        4 => {
            choose(e, "emitter_shape", 7);
            if aimed {
                n.approx.push("direction");
            }
        }
        8 => {
            choose(e, "emitter_shape", 3);
            let half = |v: &[f64]| first(v) * 0.5;
            write(e, n, "width", "emitter_size", derive(&[w], &half, true));
            set(e, "emitter_filled", EffectValue::Bool(true));
            if aimed {
                n.approx.push("direction");
            }
        }
        9 => {
            choose(e, "emitter_shape", 5);
            choose(e, "layer_reads", 1);
        }
        10 => {
            choose(e, "emitter_shape", crate::fx::phys::emit_plan::GRID);
            set(e, "grid_full", EffectValue::Bool(false));
        }
        _ => {
            choose(e, "emitter_shape", 0);
            write(e, n, "depth", "emitter_depth", derive(&[d], &first, true));
        }
    }
    if on("density_layer") && matches!(b.param("density_layer"), Some(EffectValue::Layer(Some(_))))
    {
        set(e, "emitter_density", EffectValue::Bool(true));
        if let Some(layer) = b.param("density_layer") {
            set(e, "physical_emitter_layer", layer.clone());
        }
        choose(e, "layer_reads", 1);
    }

    let fan = |v: &[f64]| match v {
        [z, s] if *s > 0.0 => (100.0 * z / s).min(1000.0),
        [z, _] if *z > 0.0 => 1000.0,
        _ => 0.0,
    };
    write(
        e,
        n,
        "spread_z",
        "fan_depth",
        derive(&[p("spread_z"), p("spread")], &fan, false),
    );

    if on("attractor") {
        let mut slots = SLOTS.iter();
        for (id, kind) in [("attractor", 1), ("vortex", 3), ("sphere", 2)] {
            if !used(p(id)) {
                continue;
            }
            let Some([kind_row, strength, direction, tilt]) = slots.next() else {
                continue;
            };
            let v0 = still(id);
            let share = if id == "sphere" { 0.5 } else { 1.0 };
            choose(
                e,
                kind_row,
                if id == "attractor" && v0 < 0.0 {
                    2
                } else {
                    kind
                },
            );
            let power = |v: &[f64]| match v {
                [f, _] if id == "vortex" => f.abs() * SWIRL,
                [f, r] => (f.abs() * r * REACH * share).sqrt(),
                _ => 0.0,
            };
            let from = [p(id), p("field_radius")];
            write(e, n, id, strength, derive(&from, &power, id == "vortex"));
            if id == "vortex" {
                let (a, t) = match (pick("vortex_axis"), v0 >= 0.0) {
                    (0, true) => (90.0, 0.0),
                    (0, false) => (-90.0, 0.0),
                    (2, true) => (0.0, -90.0),
                    (2, false) => (0.0, 90.0),
                    (_, true) => (180.0, 0.0),
                    (_, false) => (0.0, 0.0),
                };
                fixed(e, direction, a);
                fixed(e, tilt, t);
            }
        }
        if slots.len() < SLOTS.len() {
            let gap = |v: &[f64]| match v {
                [f, at] => f - at,
                _ => 0.0,
            };
            for (axis, at) in [
                ("x", "position_x"),
                ("y", "position_y"),
                ("z", "position_z"),
            ] {
                let (field, to) = match axis {
                    "x" => ("field_x", "force_offset_x"),
                    "y" => ("field_y", "force_offset_y"),
                    _ => ("field_z", "force_offset_z"),
                };
                write(e, n, field, to, derive(&[p(field), p(at)], &gap, true));
            }
            let reach = |v: &[f64]| v.first().copied().unwrap_or(0.0) * REACH;
            write(
                e,
                n,
                "field_radius",
                "force_radius",
                derive(&[p("field_radius")], &reach, true),
            );
        }
    }

    let wind = [p("wind_x"), p("wind_y"), p("wind_z")];
    if wind.iter().copied().any(used) {
        let len = |v: &[f64]| v.iter().map(|c| c * c).sum::<f64>().sqrt();
        let aim = |v: &[f64]| match v {
            [x, y, _] if len(v) > 0.0 => x.atan2(-y).to_degrees(),
            _ => 90.0,
        };
        let lean = |v: &[f64]| match v {
            [_, _, z] if len(v) > 0.0 => (-z / len(v)).clamp(-1.0, 1.0).asin().to_degrees(),
            _ => 0.0,
        };
        let drag = still("drag");
        let launch = still("initial_speed") / PX_PER_METRE;
        let weight = weight_for(drag, launch, still("life"));
        let push = |v: &[f64]| breeze_for(len(v) / PX_PER_METRE, drag, weight) * PX_PER_METRE;
        write(e, n, "wind_x", "breeze_speed", derive(&wind, &push, false));
        write(
            e,
            n,
            "wind_y",
            "breeze_direction",
            derive(&wind, &aim, false),
        );
        write(e, n, "wind_z", "breeze_tilt", derive(&wind, &lean, false));
    }

    if on("sparks") && used(p("sparks")) {
        let from = if on("sparks_from") {
            pick("sparks_from")
        } else {
            0
        };
        let same = |v: &[f64]| v.first().copied().unwrap_or(0.0);
        if from == 2 {
            let share = |v: &[f64]| (v.first().copied().unwrap_or(0.0) / 100.0).clamp(0.0, 1.0);
            let size = |v: &[f64]| share(v).max(0.01);
            write(
                e,
                n,
                "sparks",
                "trail_grain_rate",
                derive(&[p("sparks")], &same, false),
            );
            write(
                e,
                n,
                "spark_speed",
                "trail_grain_speed",
                derive(&[p("spark_speed")], &same, true),
            );
            write(
                e,
                n,
                "spark_size",
                "trail_grain_size",
                derive(&[p("spark_size")], &size, false),
            );
            write(
                e,
                n,
                "spark_inherit",
                "trail_grain_inherit",
                derive(&[p("spark_inherit")], &share, false),
            );
            n.approx.push("sparks_from");
        } else {
            choose(e, "event", if from == 1 { 1 } else { 2 });
            write(
                e,
                n,
                "sparks",
                "event_particles",
                derive(&[p("sparks")], &same, true),
            );
            write(
                e,
                n,
                "spark_life",
                "event_life",
                derive(&[p("spark_life")], &same, true),
            );
        }
        if from == 2 {
            set(
                e,
                "trail_grain_life",
                EffectValue::Float(p("spark_life").clone()),
            );
        }
    }

    let sprite = pick("mode") == 1;
    fixed(e, "brightness", BRIGHTNESS - f64::from(u8::from(sprite)));
    match pick("mode") {
        1 => choose(e, "particle_shape", 2),
        2 => {
            choose(e, "particle_shape", 0);
            let frames = |v: &[f64]| (first(v) * fps + 1.0).clamp(2.0, 32.0);
            let mut length = derive(&[p("streak_length")], &frames, true);
            if let Animation::Expression(x) = &length.prop.animation {
                if let Some(expr) = Law::Times(fps).wrap(x, cx) {
                    length.prop.animation =
                        Animation::Expression(format!("Math.max(2, Math.min(32, ({expr}) + 1))"));
                    length.expr = false;
                }
            }
            write(e, n, "streak_length", "ribbon_length", length);
            n.approx.push("streak_length");
        }
        _ => {
            choose(e, "particle_shape", 0);
            choose(e, "particle_edge", 2);
        }
    }
}

pub fn alias(
    e: &mut EffectInstance,
    id: &str,
    before: &EffectParam,
    comp_height: f64,
) -> Option<Result<(), String>> {
    if !is_physical(e) {
        return None;
    }
    let rule = rule(id)?;
    let now = e.params.iter().find(|p| p.id == id).cloned()?;
    let speed = e.float_at("particle_speed", 0.0).unwrap_or(0.0) / PX_PER_METRE;
    let cx = Cx {
        half_height: comp_height * 0.5,
        speed,
        life: e.float_at("particle_life", 0.0).unwrap_or(1.0),
    };
    let result = match (rule, &now.value) {
        (Rename(new), _) => {
            put(
                e,
                EffectParam {
                    id: new.to_owned(),
                    ..now
                },
            );
            Ok(())
        }
        (Map(new, law), EffectValue::Float(p)) => {
            let got = derive(
                &[p],
                &|v| law.at(v.first().copied().unwrap_or(0.0), &cx),
                true,
            );
            set(e, new, EffectValue::Float(got.prop));
            Ok(())
        }
        _ => Err(id.to_owned()),
    };
    put(e, before.clone());
    Some(result)
}
