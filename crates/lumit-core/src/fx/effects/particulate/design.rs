use crate::anim::{Animation, Property};
use crate::fx::noise::hash01;
use crate::fx::phys::emit_plan::GRID;
use crate::fx::schema::ParamKind;
use crate::model::{EffectInstance, EffectParam, EffectValue};

use super::systems;

const NUDGE: f64 = 0.1;

const FEWEST_NUDGED: u32 = 2;

const MOST_NUDGED: u32 = 4;

const ROWS: &[(&str, Option<(f64, f64)>)] = &[
    ("emitter_position_x", None),
    ("emitter_position_y", None),
    ("emitter_position_z", None),
    ("target_x", None),
    ("target_y", None),
    ("target_z", None),
    ("grid_columns", None),
    ("grid_rows", None),
    ("grid_planes", None),
    ("grid_spacing_x", None),
    ("grid_spacing_y", None),
    ("grid_spacing_z", None),
    ("force_offset_x", None),
    ("force_offset_y", None),
    ("force_offset_z", None),
    ("beam_offset_x", None),
    ("beam_offset_y", None),
    ("beam_offset_z", None),
    ("atmosphere_offset_x", None),
    ("atmosphere_offset_y", None),
    ("atmosphere_offset_z", None),
    ("atmosphere_width", None),
    ("atmosphere_height", None),
    ("atmosphere_depth", None),
    ("atmosphere_cells", None),
    ("atmosphere_step_rate", None),
    ("floor_height", None),
    ("physical_max_particles", None),
    ("step_rate", None),
    ("pixels_per_metre", None),
    ("simulation_speed", None),
    ("real_time_blur", None),
    ("shutter_offset", None),
    ("begin_at", None),
    ("duration", None),
    ("warm_up", None),
    ("emit_trigger", None),
    ("split_generations", None),
    ("turbulence_detail", None),
    ("grain_density", None),
    ("ribbon_length", None),
    ("physical_separation", None),
    ("physical_alignment", None),
    ("physical_cohesion", None),
    ("physical_flock_radius", None),
    ("overall_amount", Some((25.0, 200.0))),
    ("overall_launch_speed", Some((40.0, 200.0))),
    ("overall_life", Some((40.0, 200.0))),
    ("overall_spread", Some((40.0, 200.0))),
    ("overall_particle_size", Some((40.0, 250.0))),
    ("overall_heat", Some((-500.0, 800.0))),
    ("overall_brightness", Some((-1.5, 2.0))),
    ("physical_rate", Some((200.0, 12_000.0))),
    ("particle_life", Some((0.2, 6.0))),
    ("particle_size", Some((0.5, 30.0))),
    ("brightness", Some((-2.0, 3.0))),
    ("split_branches", Some((1.0, 6.0))),
    ("trail_grain_rate", Some((0.0, 6.0))),
    ("emit_burst_count", Some((0.0, 120.0))),
    ("launch_burst", Some((0.0, 120.0))),
    ("impact_burst", Some((0.0, 120.0))),
    ("event_particles", Some((0.0, 6.0))),
    ("event_2_particles", Some((0.0, 6.0))),
    ("fragments", Some((0.0, 4.0))),
];

const MOST_LOAD: f64 = 250_000.0;

const SHRINKS: &[&str] = &["physical_rate", "overall_amount", "trail_grain_rate"];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Range {
    pub soft: (f64, f64),
    pub hard: (f64, f64),
    pub whole: bool,
}

#[must_use]
pub fn range(id: &str) -> Option<Range> {
    let own = ROWS.iter().find(|(r, _)| *r == id).map(|(_, s)| *s);
    if own == Some(None) {
        return None;
    }
    let row = crate::fx::builtins::schema("particulate")?
        .params
        .iter()
        .find(|p| p.id == id)?;
    let open = |v: Option<f64>, or: f64| v.unwrap_or(or);
    let (soft, hard, whole) = match row.kind {
        ParamKind::Float { slider, hard, .. } => (
            slider,
            (open(hard.0, f64::NEG_INFINITY), open(hard.1, f64::INFINITY)),
            false,
        ),
        ParamKind::Int { slider, hard, .. } => (
            (slider.0 as f64, slider.1 as f64),
            (
                open(hard.0.map(|v| v as f64), f64::NEG_INFINITY),
                open(hard.1.map(|v| v as f64), f64::INFINITY),
            ),
            true,
        ),
        ParamKind::Slider { range, .. } => (range, range, false),
        ParamKind::Angle { .. } => ((-180.0, 180.0), (f64::NEG_INFINITY, f64::INFINITY), false),
        ParamKind::Colour { range, .. } => ((range.0, range.1.min(1.0)), range, false),
        _ => return None,
    };
    let soft = own.flatten().unwrap_or(soft);
    let soft = (soft.0.max(hard.0), soft.1.min(hard.1));
    (soft.0 <= soft.1).then_some(Range { soft, hard, whole })
}

fn row_key(id: &str) -> i32 {
    let h = id.bytes().fold(0x811c_9dc5_u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    });
    h as i32
}

fn pick(v: f64, r: Range, wide: bool, roll: impl Fn(i32) -> f64) -> f64 {
    let (lo, hi) = r.soft;
    let out = if wide {
        lo + roll(0) * (hi - lo)
    } else {
        let by = (0.5 + 0.5 * roll(1)) * NUDGE * (hi - lo);
        let to = if roll(0) < 0.5 { -by } else { by };
        (v + to).clamp(lo.min(v), hi.max(v))
    };
    let out = if r.whole { out.round() } else { out };
    let out = out.clamp(r.hard.0, r.hard.1);
    if out.is_finite() {
        out
    } else {
        v
    }
}

#[must_use]
pub fn load(e: &EffectInstance) -> f64 {
    let v = |id: &str, or: f64| e.float_at(id, 0.0).unwrap_or(or).max(0.0);
    let amount = v("overall_amount", 100.0) / 100.0;
    let life = v("particle_life", 1.0) * v("overall_life", 100.0) / 100.0;
    let k = v("split_chance", 0.0) * v("split_branches", 0.0);
    let split: f64 = (1..=v("split_generations", 0.0).min(8.0) as i32)
        .map(|g| k.powi(g))
        .sum();
    let trail = v("trail_grain_rate", 0.0) * amount * life;
    let on_grid = matches!(e.param("emitter_shape"), Some(EffectValue::Choice(GRID)))
        && matches!(e.param("grid_full"), Some(EffectValue::Bool(true)));
    let burst = match e.param("burst_mode") {
        Some(EffectValue::Choice(1..)) if on_grid => ["grid_columns", "grid_rows", "grid_planes"]
            .map(|id| v(id, 1.0).round().clamp(1.0, 1000.0))
            .iter()
            .product(),
        _ => v("emit_burst_count", 0.0),
    };
    let bursts = burst + v("launch_burst", 0.0) + v("impact_burst", 0.0);
    (v("physical_rate", 0.0) * amount * life + bursts) * (1.0 + split) * (1.0 + trail)
}

fn shrink(out: &mut EffectInstance, varied: &[&str], most: f64) {
    let now = load(out);
    if now <= most || !now.is_finite() {
        return;
    }
    let Some(p) = out
        .params
        .iter_mut()
        .find(|p| varied.contains(&p.id.as_str()) && SHRINKS.contains(&p.id.as_str()))
    else {
        return;
    };
    if let EffectValue::Float(prop) = &mut p.value {
        if let Some(v) = fixed_value(prop) {
            *prop = Property::fixed(v * most / now);
        }
    }
}

fn fixed_value(p: &Property) -> Option<f64> {
    match p.animation {
        Animation::Static(v) => Some(v),
        _ => None,
    }
}

#[must_use]
pub fn vary(
    e: &EffectInstance,
    rows: &[&str],
    locked: &[&str],
    seed: u32,
    variant: u32,
    wide: bool,
) -> EffectInstance {
    let member = systems::part_of(e).is_some();
    let open = |p: &EffectParam| {
        let id = p.id.as_str();
        let fixed = match &p.value {
            EffectValue::Float(prop) => fixed_value(prop).is_some(),
            EffectValue::Colour(channels) => channels.iter().any(|c| fixed_value(c).is_some()),
            _ => false,
        };
        fixed
            && rows.contains(&id)
            && !locked.contains(&id)
            && !(member && systems::shared(id))
            && range(id).is_some()
    };
    let mut chosen: Vec<(f32, &str)> = e
        .params
        .iter()
        .filter(|p| open(p))
        .map(|p| (hash01(seed, variant, row_key(&p.id), 7, 0), p.id.as_str()))
        .collect();
    if !wide {
        chosen.sort_by(|a, b| a.0.total_cmp(&b.0));
        let span = MOST_NUDGED - FEWEST_NUDGED + 1;
        let most = FEWEST_NUDGED + (hash01(seed, variant, 0, 8, 0) * span as f32) as u32;
        chosen.truncate(most as usize);
    }
    let chosen: Vec<&str> = chosen.into_iter().map(|(_, id)| id).collect();
    let mut out = e.clone();
    let mut varied = Vec::new();
    for p in &mut out.params {
        let id = p.id.as_str();
        if !chosen.contains(&id) {
            continue;
        }
        let Some(r) = range(id) else {
            continue;
        };
        varied.push(id.to_owned());
        let key = row_key(id);
        let roll = |k: i32, j: i32| f64::from(hash01(seed, variant, key, k, j));
        match &mut p.value {
            EffectValue::Float(prop) => {
                if let Some(v) = fixed_value(prop) {
                    *prop = Property::fixed(pick(v, r, wide, |j| roll(0, j)));
                }
            }
            EffectValue::Colour(channels) => {
                for (k, c) in (0..3).zip(channels.iter_mut()) {
                    if let Some(v) = fixed_value(c) {
                        *c = Property::fixed(pick(v, r, wide, |j| roll(k + 1, j)));
                    }
                }
            }
            _ => {}
        }
    }
    let varied: Vec<&str> = varied.iter().map(String::as_str).collect();
    for _ in SHRINKS {
        shrink(&mut out, &varied, load(e).max(MOST_LOAD));
    }
    out
}

pub fn copy_rows(from: &EffectInstance, to: &mut EffectInstance, rows: &[&str]) {
    let wanted = |p: &&EffectParam| rows.contains(&p.id.as_str()) && !systems::shared(&p.id);
    for p in from.params.iter().filter(wanted) {
        match to.params.iter_mut().find(|q| q.id == p.id) {
            Some(q) => *q = p.clone(),
            None => to.params.push(p.clone()),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn variants_repeat_for_a_seed_and_stay_inside_hard_ranges() {
        let mut e = crate::fx::builtins::instantiate("particulate").expect("particulate");
        crate::fx::builtins::backfill_builtin_params(std::slice::from_mut(&mut e));
        let ids: Vec<String> = e.params.iter().map(|p| p.id.clone()).collect();
        let rows: Vec<&str> = ids.iter().map(String::as_str).collect();
        let mut moved = 0;
        for wide in [false, true] {
            for variant in 0..9 {
                let a = vary(&e, &rows, &[], 7, variant, wide);
                assert_eq!(a.params, vary(&e, &rows, &[], 7, variant, wide).params);
                assert!(load(&a) <= load(&e).max(MOST_LOAD) * 1.001);
                for (p, was) in a.params.iter().zip(&e.params) {
                    let Some(r) = range(&p.id) else {
                        assert_eq!(p, was, "{} is not varied", p.id);
                        continue;
                    };
                    let values: Vec<f64> = match &p.value {
                        EffectValue::Float(v) => vec![v.value_at(0.0)],
                        EffectValue::Colour(c) => c.iter().map(|v| v.value_at(0.0)).collect(),
                        _ => continue,
                    };
                    for v in values {
                        assert!(
                            v.is_finite() && (r.hard.0..=r.hard.1).contains(&v),
                            "{} {v}",
                            p.id
                        );
                    }
                    moved += usize::from(p != was);
                }
                let changed = a.params.iter().zip(&e.params).filter(|(p, was)| p != was);
                assert!(wide || changed.count() <= MOST_NUDGED as usize);
            }
        }
        assert!(moved > 100);
        let locked = vary(&e, &rows, &rows, 7, 0, true);
        assert_eq!(locked.params, e.params);
    }
}
