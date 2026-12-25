use lumit_core::anim::{Animation, Property};
use lumit_core::fx::effects::particulate::rows_emitter::PhysicalEmitter;
use lumit_core::fx::phys::emit_plan::{self, spawns, Splits, Walk};
use lumit_core::fx::phys::living::Living;
use lumit_core::fx::phys::settings::Settings;
use lumit_core::fx::phys::timeline::{Clock, Timing};
use lumit_core::fx::points::stepped::sim::{hit_layers, LOOK_ROWS};
use lumit_core::fx::points::{burst_count, Burst};
use lumit_core::graph::{InputRef, NodeRef};
use lumit_core::model::EffectValue;
use lumit_gpu::fx::phys_sim::kid_cap;
use lumit_gpu::GpuContext;

use super::phys::{settings_at, Live};
use super::phys_kept::{kept_at, kept_frames};
use super::{bake, phys_air, reads, Source, KEEP_EVERY};

const AIM_ROWS: &[&str] = &[
    "emitter_position_x",
    "emitter_position_y",
    "emitter_position_z",
    "target_x",
    "target_y",
    "target_z",
    "emitter_direction",
    "emitter_tilt",
    "breeze_speed",
    "breeze_direction",
    "breeze_tilt",
    "turbulence",
];

impl Live {
    fn stand(&mut self, walk: Walk, whole: i64) {
        self.walk = Some(walk);
        self.whole = whole;
        self.living = Living::known(&walk);
    }
}

#[derive(Debug, Clone, Copy)]
struct Begun {
    walk: Walk,
    whole: i64,
}

#[cfg(test)]
thread_local! {
    static ALWAYS_WHOLE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn bursts_of(
    dt: f64,
    clock: Clock,
    rows: impl Fn(i64) -> Option<PhysicalEmitter>,
) -> Vec<emit_plan::Burst> {
    let Some(e) = (clock.frame >= 0).then(|| rows(clock.frame)).flatten() else {
        return Vec::new();
    };
    let high = Burst::from_code(e.burst_mode) == Burst::Trigger
        && clock.frame > 0
        && rows(clock.frame - 1).is_some_and(|b| b.emit_trigger > 0.5);
    let count = burst_count(
        e.burst_mode,
        e.burst_size(),
        e.emit_burst_interval,
        clock.frame - (f64::from(e.begin_at.max(0.0)) / dt - 1e-3).ceil() as i64,
        e.emit_trigger > 0.5 && !high,
    );
    (count > 0)
        .then_some(emit_plan::Burst {
            at: clock.time,
            count,
            mode: 0,
        })
        .into_iter()
        .collect()
}

fn emitter_at(src: &Source<'_>, frame: i64) -> Option<PhysicalEmitter> {
    reads::inputs(src, frame as f64 * src.dt).map(|i| i.rows.physical_emitter)
}

pub(super) fn bursts(src: &Source<'_>, clock: Clock) -> Vec<emit_plan::Burst> {
    bursts_of(src.dt, clock, |frame| emitter_at(src, frame))
}

fn births_hold_still(src: &Source<'_>) -> bool {
    let free = |id: &str| AIM_ROWS.contains(&id) || LOOK_ROWS.contains(&id);
    let fixed = |p: &Property| matches!(p.animation, Animation::Static(_));
    let wired = src.layer.graph.edges.iter().any(|e| {
        matches!(&e.to, InputRef::Param { node: NodeRef::Effect(n), port }
            if *n == src.inst.id && !free(port.as_str()))
    });
    !wired
        && src
            .inst
            .params
            .iter()
            .filter(|p| !free(p.id.as_str()))
            .all(|p| match &p.value {
                EffectValue::Float(v) => fixed(v),
                EffectValue::Point(x, y) => fixed(x) && fixed(y),
                EffectValue::Colour(c) => c.iter().all(fixed),
                _ => true,
            })
}

fn begun(src: &Source<'_>, timing: &Timing, cap: u32, whole: i64) -> Option<Walk> {
    let still = births_hold_still(src);
    let touches = hit_layers(src.comp, src.inst, src.layer.id)
        .next()
        .is_some();
    let mut held: Option<(Settings, PhysicalEmitter)> = None;
    let mut walk = Walk::start(timing);
    let mut living = Living::of(&walk);
    let mut crowded = None;
    let roomy = u64::from(cap);
    let split_room = roomy.min(u64::from(kid_cap(cap)));
    let first = settings_at(src, 0)?;
    let least = if spawns(&first, true) {
        split_room
    } else {
        roomy
    };
    let never = super::alive::most(src, &first).is_some_and(|n| n <= least);
    while walk.clock.frame < whole {
        if crate::cancel::requested() {
            return None;
        }
        let frame = walk.clock.frame;
        let (s, due) = if let Some((s, e)) = held {
            (s, bursts_of(src.dt, walk.clock, |_| Some(e)))
        } else {
            let s = settings_at(src, frame)?;
            if still {
                held = emitter_at(src, 0).map(|e| (s, e));
            }
            (s, bursts(src, walk.clock))
        };
        let splits = Splits::of(&s, touches)?;
        if s.flock[0] > 0.0 || s.atmos_model != 0 {
            return None;
        }
        let (next, _, launches) = walk.born(timing, &s, &due, cap);
        let born: u64 = launches.iter().map(|l| u64::from(l.count)).sum();
        let room = if spawns(&s, touches) {
            split_room
        } else {
            roomy
        };
        if !never && living.slots(&walk, born, splits) > room {
            crowded = Some(frame);
        }
        walk = living.step(&walk, next, &s, Some(splits));
    }
    let from = living.oldest().unwrap_or(walk);
    if crowded.is_some_and(|frame| frame >= from.clock.frame) {
        return None;
    }
    Some(Walk { bound: 0, ..from })
}

fn nearer(
    src: &Source<'_>,
    timing: &Timing,
    cap: u32,
    (target, reached): (i64, i64),
    left: Option<i64>,
) -> Option<Begun> {
    #[cfg(test)]
    if ALWAYS_WHOLE.with(std::cell::Cell::get) {
        return None;
    }
    let kept = |frame: i64| frame.div_euclid(KEEP_EVERY) * KEEP_EVERY;
    let made = |whole: i64| {
        begun(src, timing, cap, whole)
            .filter(|walk| walk.clock.frame > reached)
            .map(|walk| Begun { walk, whole })
    };
    let whole = kept(target);
    let near = made(whole)?;
    let first = near.walk.clock.frame;
    let back = left.is_some_and(|left| left > target && left - target <= whole - first);
    if back {
        return made(kept(first));
    }
    Some(near)
}

pub(super) fn start_from(
    ctx: &GpuContext,
    src: &Source<'_>,
    live: &mut Live,
    target: i64,
    timing: &Timing,
) {
    super::phys_kept::landed(ctx, live);
    let start = Walk::start(timing);
    let first = start.clock.frame;
    let name = live.name;
    let left = live.walk.map(|w| w.clock.frame);
    let air_at = |k: i64| phys_air::at(ctx, src, &name, k, first);
    let here = live
        .walk
        .filter(|w| w.clock.frame <= target && live.whole <= target);
    let above = here.map_or(first - 1, |w| w.clock.frame);
    let kept = kept_frames(ctx, &name, (target, above + 1), false)
        .into_iter()
        .find_map(|k| kept_at(ctx, &name, k, &live.work).filter(|_| air_at(k)));
    let reached = if let Some(kept) = kept {
        live.work.restore(ctx, &kept.buffer);
        live.stand(kept.walk, i64::MIN);
        Some(kept.walk.clock.frame)
    } else {
        here.map(|w| w.clock.frame).filter(|r| air_at(*r))
    };
    if reached.is_some_and(|r| target - r <= KEEP_EVERY) {
        return;
    }
    let cap = live.work.cap;
    let begun = nearer(src, timing, cap, (target, reached.unwrap_or(first)), left);
    let after = begun.map(|b| b.walk.clock.frame).or(reached);
    let from = after.map_or(first, |r| r + 1);
    let spilled = kept_frames(ctx, &name, (target, from), true)
        .into_iter()
        .find_map(|k| kept_at(ctx, &name, k, &live.work).filter(|_| air_at(k)));
    if let Some(kept) = spilled {
        live.work.restore(ctx, &kept.buffer);
        live.stand(kept.walk, i64::MIN);
        return;
    }
    let most = live.work.state.size();
    let baked = bake::nearest_phys(src.inst.id, &name, target, after, most)
        .filter(|(walk, _)| air_at(walk.clock.frame));
    if let Some((walk, bytes)) = baked {
        if live.work.write(ctx, &bytes) {
            live.stand(walk, i64::MIN);
            return;
        }
        live.walk = None;
    }
    if let Some(begun) = begun {
        live.work.clear(ctx);
        live.stand(begun.walk, begun.whole);
    } else if live.walk.is_none() || reached.is_none() {
        live.work.clear(ctx);
        if air_at(first) {
            live.stand(start, i64::MIN);
        } else {
            super::phys::refuse(ctx, phys_air::refusal(ctx, src));
            live.walk = None;
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::sim::alive::ALL_RESERVED;
    use crate::sim::{let_go, phys, phys_air, walked_here};
    use lumit_core::anim::{Keyframe, SideInterp};
    use lumit_core::model::Document;
    use lumit_core::time::Rational;
    use lumit_gpu::fx::phys_sim::{HEAD_BYTES, PART_BYTES};
    use std::sync::Arc;
    use uuid::Uuid;

    fn moving(from: f64, to: f64) -> EffectValue {
        let key = |time: i64, value: f64| Keyframe {
            time: Rational::new(time, 1).unwrap(),
            value,
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        };
        EffectValue::Float(Property {
            animation: Animation::Keyframed(vec![key(0, from), key(4, to)]),
            extra: serde_json::Map::new(),
        })
    }

    type Rows = Vec<(&'static str, EffectValue)>;

    fn one(rows: Rows) -> (Arc<Document>, Uuid, Uuid, Uuid) {
        let (doc, comp, layer, [effect, _]) = phys_air::tests::document();
        let mut doc = Document::clone(&doc);
        let effects = &mut doc.comp_mut(comp).unwrap().layers[0].effects;
        effects.truncate(1);
        let still = ("atmosphere_model", EffectValue::Choice(0));
        for (id, value) in rows.into_iter().chain([still]) {
            let row = effects[0].params.iter_mut().find(|p| p.id == id);
            row.unwrap_or_else(|| panic!("no row {id}")).value = value;
        }
        (Arc::new(doc), comp, layer, effect)
    }

    fn any_child(state: &[u8]) -> bool {
        state[HEAD_BYTES as usize..]
            .chunks_exact(PART_BYTES as usize)
            .any(|particle| particle[60] > 0)
    }

    #[test]
    fn a_splitting_system_is_the_same_in_the_room_it_can_fill() {
        let Some(ctx) = lumit_gpu::test_support::lease() else {
            return;
        };
        let fixed = |v: f64| EffectValue::Float(Property::fixed(v));
        let (doc, comp, layer, effect) = one(vec![
            ("material", EffectValue::Choice(1)),
            ("split_chance", fixed(40.0)),
            ("burn_length", fixed(0.2)),
            ("physical_rate", fixed(3000.0)),
            ("particle_speed", fixed(3000.0)),
            ("launch_spread", fixed(180.0)),
            ("emitter_position_y", fixed(100.0)),
            ("floor_on", EffectValue::Bool(true)),
            ("floor_height", fixed(140.0)),
            ("shatter", fixed(60.0)),
            ("particle_life", fixed(0.5)),
            ("physical_max_particles", fixed(1_000_000.0)),
        ]);
        let walk = |full: bool| {
            ALL_RESERVED.with(|all| all.set(full));
            let_go();
            let states = [7, 20, 45, 30].map(|frame| {
                let work = phys::walk_to(&ctx, &doc, comp, layer, effect, frame).unwrap();
                (work.cap, work.read(&ctx).unwrap())
            });
            ALL_RESERVED.with(|all| all.set(false));
            states
        };
        let (full, less) = (walk(true), walk(false));
        for ((most, a), (cap, b)) in full.iter().zip(&less) {
            assert!(*most == 1_000_000 && *cap < 500_000, "{cap} of {most}");
            assert!(b.len() > 10_000 && any_child(b), "children to compare");
            assert!(a == b, "the same particles in the same order");
        }
        let_go();
    }

    #[test]
    fn a_burst_puts_one_particle_on_every_grid_point() {
        use lumit_core::fx::phys::{emit_plan, prepared, twin};
        let Some(ctx) = lumit_gpu::test_support::lease() else {
            return;
        };
        let fixed = |v: f64| EffectValue::Float(Property::fixed(v));
        let (doc, comp, layer, effect) = one(vec![
            ("emitter_shape", EffectValue::Choice(emit_plan::GRID)),
            ("grid_columns", fixed(7.0)),
            ("grid_rows", fixed(5.0)),
            ("grid_planes", fixed(3.0)),
            ("grid_spacing_y", fixed(80.0)),
            ("grid_spacing_z", fixed(40.0)),
            ("emitter_turn", fixed(30.0)),
            ("burst_mode", EffectValue::Choice(1)),
            ("physical_rate", fixed(0.0)),
            ("particle_speed", fixed(0.0)),
            ("weight", fixed(0.0)),
            ("turbulence", fixed(0.0)),
            ("material", EffectValue::Choice(0)),
            ("particle_life", fixed(60.0)),
        ]);
        let read = |frame: i64| {
            let work = phys::walk_to(&ctx, &doc, comp, layer, effect, frame).unwrap();
            work.read(&ctx).unwrap()
        };
        let_go();
        for frame in 0..12 {
            read(frame);
        }
        let played = read(12);
        let_go();
        let jumped = read(12);
        assert!(played == jumped, "a jump lands where playing does");
        let_go();

        let src = Source::find(&doc, comp, layer, effect, lumit_core::fx::drivers::NO_CLONE);
        let s = settings_at(&src.unwrap(), 12).unwrap();
        let centre = emit_plan::pose(&s, 0.0).pos;
        let (sin, cos) = s.shape_turn.sin_cos();
        let mut points = std::collections::HashSet::new();
        let particles = jumped[HEAD_BYTES as usize..].chunks_exact(PART_BYTES as usize);
        for particle in particles {
            let word = |i: usize| u32::from_le_bytes(particle[i * 4..][..4].try_into().unwrap());
            let id = word(13);
            let seed = prepared::seed_hash(s.seed);
            let [x, y, z] = twin::grid_point(id, s.grid_points, s.box_extent, seed);
            let want = [x * cos - y * sin, x * sin + y * cos, z];
            for (k, w) in want.into_iter().enumerate() {
                let got = f32::from_bits(word(k)) - centre[k];
                assert!((got - w).abs() < 1e-4, "particle {id}: {got} for {w}");
            }
            points.insert([x, y, z].map(f32::to_bits));
        }
        assert_eq!(points.len(), 7 * 5 * 3);
        assert_eq!(jumped.len(), (HEAD_BYTES + 105 * PART_BYTES) as usize);
    }

    #[test]
    fn a_walk_from_the_oldest_living_particle_is_the_whole_walk() {
        let Some(ctx) = lumit_gpu::test_support::lease() else {
            return;
        };
        let fixed = |v: f64| EffectValue::Float(Property::fixed(v));
        let light = vec![
            ("material", EffectValue::Choice(0)),
            ("particle_life_jitter", fixed(20.0)),
            ("physical_rate", fixed(3000.0)),
            ("emitter_position_x", moving(40.0, 400.0)),
        ];
        let sparks = vec![
            ("material", EffectValue::Choice(1)),
            ("split_chance", fixed(0.0)),
            ("physical_rate", moving(500.0, 9000.0)),
            ("ribbon_length", fixed(4.0)),
        ];
        let splitting = vec![
            ("material", EffectValue::Choice(1)),
            ("split_branches", fixed(3.0)),
            ("burn_length", fixed(0.2)),
            ("physical_rate", moving(1000.0, 3000.0)),
        ];
        let shattering = vec![
            ("material", EffectValue::Choice(1)),
            ("split_chance", fixed(0.0)),
            ("physical_rate", moving(250.0, 500.0)),
            ("particle_speed", fixed(3000.0)),
            ("launch_spread", fixed(180.0)),
            ("emitter_position_y", fixed(100.0)),
            ("floor_on", EffectValue::Bool(true)),
            ("floor_height", fixed(140.0)),
            ("shatter", fixed(60.0)),
        ];
        let cases = [
            (light, false),
            (sparks, false),
            (splitting, true),
            (shattering, true),
        ];
        for (rows, children) in cases {
            let shared = [
                ("particle_life", fixed(0.5)),
                ("physical_max_particles", fixed(60_000.0)),
            ];
            let (doc, comp, layer, effect) = one(rows.into_iter().chain(shared).collect());
            let walk = |whole: bool| {
                ALWAYS_WHOLE.with(|w| w.set(whole));
                let_go();
                let before = walked_here();
                let mut first = None;
                let states = [100, 101, 113, 90, 97, 40, 120].map(|frame| {
                    let work = phys::walk_to(&ctx, &doc, comp, layer, effect, frame).unwrap();
                    first.get_or_insert(walked_here() - before);
                    work.read(&ctx).unwrap()
                });
                (states, first.unwrap())
            };
            let (whole, all) = walk(true);
            let (near, few) = walk(false);
            assert!(all >= 100, "{all} frames walked");
            assert!(few < 70, "{few} frames walked");
            assert!(!children || near.iter().any(|state| any_child(state)));
            for (a, b) in whole.iter().zip(&near) {
                assert!(a.len() > 10_000, "particles to compare");
                assert!(a == b, "the same particles in the same order");
            }
            let_go();
        }
    }
}
