use super::emit_plan::{self, Walk};
use super::settings::{ForceShape, ForceSlot, Settings};
use super::{flakes, forces, prepared::Prepared, timeline};
use crate::fx::effects::particulate::{systems, Particulate};
use crate::fx::markers::MarkerContext;
use crate::fx::params::Params;
use crate::fx::registry::EffectMetadata;
use crate::fx::tests::resolve_bag;
use crate::time::FrameRate;

#[test]
fn a_grid_visits_every_point_once_a_round() {
    for n in [1, 2, 3, 60, 28_428, 65_536] {
        for seed in [0, 7, u32::MAX] {
            let mut seen = vec![false; n as usize];
            for i in 0..n {
                let at = super::twin::shuffled(i, n, seed) as usize;
                assert!(!std::mem::replace(&mut seen[at], true), "{at} of {n} twice");
            }
        }
    }
}

#[test]
#[allow(clippy::unwrap_used)]
fn promoting_and_replacing_systems_preserves_the_scene_and_neighbouring_effects() {
    use crate::fx::builtins::instantiate;
    use crate::fx::tests::fixed;
    let mut first = instantiate("particulate").unwrap();
    let mut second = instantiate("particulate").unwrap();
    let blur = instantiate("blur").unwrap();
    let (a, b, outside) = (first.id, second.id, blur.id);
    first.custom_name = Some("Fountain".to_owned());
    for (effect, id, v) in [
        (&mut first, "floor_height", 357.0),
        (&mut second, "physical_rate", 131.0),
    ] {
        effect.params.iter_mut().find(|p| p.id == id).unwrap().value = fixed(v);
    }
    let mut stack = vec![first, blur];
    assert_eq!(systems::add(&mut stack, a, vec![second]), 1);
    let copy = systems::duplicate(&mut stack, a).unwrap();
    assert_ne!(stack[0].param("seed"), stack[1].param("seed"));
    assert!(systems::move_system(&mut stack, b, 0));
    assert_eq!(systems::with_members(&stack, &[b]), [b, a, copy]);
    assert_eq!(stack[0].float_at("floor_height", 0.0), Some(357.0));
    assert_eq!(stack[0].float_at("physical_rate", 0.0), Some(131.0));
    let saved = systems::taken(&stack, stack[0].clone());
    assert!(systems::one_effect(&saved));
    let text = crate::preset::to_json("Fountain", &saved).unwrap();
    let restored = crate::preset::instantiated(&crate::preset::from_json(&text).unwrap());
    assert!(systems::reorder(&mut stack, b, 3));
    assert_eq!(stack[0].id, outside);
    assert!(systems::remove_system(&mut stack, b));
    assert_eq!(systems::with_members(&stack, &[a]), [a, copy]);
    assert!(systems::remove_system(&mut stack, copy));
    assert!(systems::replace(&mut stack, a, restored));
    assert_eq!(stack[1].id, a);
    assert_eq!(stack[1].float_at("physical_rate", 0.0), Some(131.0));
    assert_eq!(systems::with_members(&stack, &[a]).len(), 3);
    let ids: std::collections::BTreeSet<_> = stack.iter().map(|e| e.id).collect();
    assert_eq!(ids.len(), stack.len());
    assert!(systems::remove(&mut stack, a));
    assert_eq!(stack.len(), 1);
    assert_eq!(stack[0].id, outside);
}

#[test]
#[allow(clippy::unwrap_used)]
fn preset_drags_address_existing_rows_and_preserve_depth_in_flat_views() {
    use super::wires::{self, Grip};
    use crate::fx::particle_presets::{fit, start_at, PRESETS};

    for (_, name, text, _) in PRESETS {
        let mut effects = crate::preset::from_json(text).unwrap().effects;
        fit(text, &mut effects, (540, 960), (540, 960));
        start_at(&mut effects, 0.5);
        systems::settle(&mut effects);
        for e in effects {
            let bag = resolve_bag(
                std::slice::from_ref(&e),
                0.5,
                960.0,
                1.0,
                &MarkerContext::NONE,
            );
            let r = Particulate::read(Params::new(&bag));
            let s = r.physical_settings(1.0);
            for flat in [true, false] {
                let wire = wires::build(&r, &s, 0.5, true, flat, [540.0, 960.0]);
                for p in wire
                    .lines
                    .iter()
                    .chain(&wire.faint)
                    .flatten()
                    .chain(wire.arrows.iter().flatten())
                {
                    assert!(p.iter().all(|x| x.is_finite()), "{name}");
                }
                for handle in wire.handles {
                    let [x, y, z] = handle.at;
                    let edits = handle.drag([x + 12.0, y - 5.0, z + 6.0], flat);
                    assert!(!edits.is_empty(), "{name}: {handle:?}");
                    for &(row, value) in &edits {
                        assert!(e.param(row).is_some() && value.is_finite(), "{name}: {row}");
                        if flat {
                            assert!(!row.ends_with("_z"), "{name}: {row}");
                        }
                    }
                    if let Grip::Move { rows, was } = handle.grip {
                        assert_eq!(edits.len(), if flat { 2 } else { 3 });
                        for (i, &(row, v)) in edits.iter().enumerate() {
                            assert_eq!(row, rows[i]);
                            let delta = [12.0, -5.0, 6.0][i];
                            assert!((v - was[i] - delta).abs() < 0.001, "{name}: {row}");
                        }
                    }
                }
            }
        }
    }
}

#[test]
#[allow(clippy::unwrap_used)]
fn replaying_a_preset_recreates_the_same_gpu_inputs_and_air_motion() {
    use super::look::Look;
    use crate::fx::particle_presets::PRESETS;
    for (_, name, text, _) in PRESETS {
        let mut effects = crate::preset::from_json(text).unwrap().effects;
        crate::fx::builtins::backfill_builtin_params(&mut effects);
        systems::settle(&mut effects);
        for e in effects {
            let bag = resolve_bag(
                std::slice::from_ref(&e),
                0.0,
                1080.0,
                1.0,
                &MarkerContext::NONE,
            );
            let s = Particulate::read(Params::new(&bag)).physical_settings(1.0);
            let timing = emit_plan::timing(FrameRate::new(30000, 1001).unwrap(), &s);
            let cap = u32::try_from(s.most_alive).unwrap();
            let walk = Walk::start(&timing);
            let (saved, first) = walk.next(&timing, s, &[], cap);
            let (next, plan) = saved.next(&timing, s, &[], cap);
            let (_, replay) = walk.next(&timing, s, &[], cap).0.next(&timing, s, &[], cap);
            assert_eq!(first.poses[1], plan.poses[0], "{name}");
            assert!(next.bound <= cap && plan.bound == next.bound, "{name}");
            assert_eq!(plan.derived_bytes(), replay.derived_bytes(), "{name}");
            assert_eq!(plan.air_bytes(), replay.air_bytes(), "{name}");
            assert_eq!(plan.settings_bytes(), replay.settings_bytes(), "{name}");
            let look = Look::new(&s, &plan.derived);
            assert_eq!(
                look.bytes(),
                Look::new(&s, &replay.derived).bytes(),
                "{name}"
            );
            assert!(look.ramp.iter().flatten().all(|v| v.is_finite()), "{name}");
            let dt = plan.span.end - plan.span.begin;
            let steps = emit_plan::steps(&s, &plan.derived, dt);
            assert!(steps > 0 && steps < 1_000_000, "{name}");
            let at = plan.poses[0];
            let t = plan.span.begin as f32;
            let sample = |p: &emit_plan::Plan| {
                let amp = forces::turb_amp(&p.air, 0.25, t);
                let pos = [at.pos[0] + 0.2, at.pos[1] + 0.1, at.pos[2]];
                forces::air_speed(&p.air, &p.derived, (at.pos, at.axis), pos, t, amp)
            };
            let (speed, grip) = sample(&plan);
            assert!(speed.iter().all(|v| v.is_finite()) && grip >= 0.0, "{name}");
            assert_eq!((speed, grip), sample(&replay), "{name}");
        }
    }
}

#[test]
fn shrinking_a_flake_preserves_its_coverage_and_premultiplied_light() {
    for family in 0..flakes::FAMILIES {
        let data = flakes::family(family);
        assert_eq!(data.len(), flakes::PER_SHAPE * flakes::SHAPES);
        for shape in data.chunks_exact(flakes::PER_SHAPE) {
            let mut levels = shape;
            let mut reference = None;
            for level in 0..flakes::LEVELS {
                let (pixels, rest) = levels.split_at((flakes::SIDE >> level).pow(2));
                levels = rest;
                let mut area = 0.0_f64;
                let mut light = 0.0_f64;
                for &[alpha, shade] in pixels {
                    assert!((0.0..=1.0).contains(&alpha));
                    area += f64::from(alpha);
                    light += f64::from(alpha * shade);
                }
                let area = area / pixels.len() as f64;
                let light = light / pixels.len() as f64;
                assert!(area > 0.0 && area < 1.0 && light > 0.0);
                let (a, l) = *reference.get_or_insert((area, light));
                assert!((area - a).abs() < 1e-6 && (light - l).abs() < 1e-6);
            }
            assert!(levels.is_empty());
        }
    }
}

#[test]
#[allow(clippy::unwrap_used)]
fn a_shot_crossing_frame_boundaries_has_one_launch_and_one_impact() {
    let s = Settings {
        shape: emit_plan::SHOT,
        origin: [0.0; 3],
        target: [4.0, 0.0, 0.0],
        origin_shift: [0.0; 3],
        origin_speed: [0.0; 3],
        orbit_radius: 0.0,
        shot_launch_burst: 7.0,
        shot_impact_burst: 11.0,
        shot_time: 0.5,
        shot_wobble: 0.25,
        births_from: 0.0,
        births_until: 1.0,
        birth_rate: 19.0,
        warm_up: 0.25,
        shutter_offset: 0.0,
        sim_speed: 1.0,
        ..Settings::default()
    };
    let timing = emit_plan::timing(FrameRate::new(8, 1).unwrap(), &s);
    let mut walk = Walk::start(&timing);
    assert_eq!(walk.clock.frame, -2);
    let mut spans = Vec::new();
    let mut serial = 0;
    let mut events = Vec::new();
    for frame in -2..7 {
        let (next, plan) = walk.next(&timing, s, &[], 100);
        let (replayed, again) = walk.next(&timing, s, &[], 100);
        assert_eq!(next, replayed);
        assert_eq!(plan.launches, again.launches);
        assert_eq!(plan.poses, again.poses);
        assert_eq!(plan.poses[0].pos[0], (frame as f32).clamp(0.0, 4.0));
        for launch in plan.launches {
            assert_eq!(launch.base, serial);
            serial += u64::from(launch.count);
            if launch.mode != 0 {
                events.push((frame, launch.mode, launch.count));
            } else {
                assert!((0..4).contains(&frame));
            }
        }
        spans.push(plan.span);
        walk = next;
    }
    assert_eq!(events, [(0, 1, 7), (4, 2, 11)]);
    assert_eq!(serial, 7 + 9 + 11);
    let frozen = Settings {
        sim_speed: 0.0,
        ..s
    };
    let (_, paused) = walk.next(&timing, frozen, &[], 100);
    assert!(paused.launches.is_empty());
    spans.push(paused.span);
    let shutter = timeline::shutter(&timing, &spans, 180.0, 1.0).unwrap();
    assert_eq!(shutter.close - shutter.open, timing.frame_seconds() / 2.0);
    assert_eq!(shutter.first, spans.len() - 2);
    assert_eq!(shutter.last, shutter.first);
}

#[test]
fn a_force_stops_at_the_rounded_ends_of_its_cylinder() {
    let mut s = Settings::default();
    s.force_forms[0] = ForceShape {
        span: 4.0,
        first: 2.0,
        second: 1.0,
        hold: 0.5,
        fade: 0.5,
        ..ForceShape::DEFAULT
    };
    let inside = [0.25, 2.5, 0.0];
    for what in 1..=7 {
        s.force_slots[0] = ForceSlot {
            what,
            at: [0.0; 3],
            reach: 1.0,
            ..ForceSlot::DEFAULT
        };
        let d = Prepared::new(&s);
        for outside in [[0.0, 3.0, 0.0], [1.0, 0.0, 0.0], [0.9, -2.9, 0.0]] {
            assert_eq!(forces::forces_flow(&d, outside, 0.5, 1.0), ([0.0; 3], 0.0));
            assert_eq!(forces::accel(&d, outside), [0.0; 3]);
            assert_eq!(forces::brake(&d, outside), 0.0);
            assert!(!forces::kills(&d, outside));
        }
        let (air, grip) = forces::forces_flow(&d, inside, 0.5, 1.0);
        let a = forces::accel(&d, inside);
        let brake = forces::brake(&d, inside);
        let v = forces::speed_update([0.0, 0.0, 1.0], air, 0.0, grip, brake, ([0.0; 3], a), 0.1);
        match what {
            1 => assert!(v[0] < 0.0),
            2 => assert!(v[0] > 0.0),
            3 => assert!(air[2] < 0.0),
            4 => assert_ne!(air, [0.0; 3]),
            5 => assert!(v[1] > 0.0),
            6 => assert!(v[2] > 0.0 && v[2] < 1.0),
            _ => assert!(forces::kills(&d, inside)),
        }
    }
}
