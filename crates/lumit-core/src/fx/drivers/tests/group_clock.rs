use super::*;
use crate::anim::{Animation, Keyframe, Property, SideInterp};
use crate::fx::markers::MarkerContext;
use crate::group::{retime::GroupClocks, LayerGroup};
use crate::markers::Marker;
use crate::time::Rational;

struct Knocks;

impl AudioTap for Knocks {
    fn samples(&self, _: Uuid, _: f64, _: f64, _: &mut Vec<f32>) -> Option<f64> {
        None
    }

    fn onsets(
        &self,
        _: Option<Uuid>,
        _: Option<Uuid>,
        _: u32,
        until: f64,
        _: &dyn Fn(f64) -> f64,
        out: &mut Vec<(f64, f32)>,
    ) -> bool {
        out.extend([(1.0, 1.0), (3.0, 1.0)]);
        out.retain(|(t, _)| *t <= until);
        true
    }

    fn levels(
        &self,
        _: Option<Uuid>,
        _: Option<Uuid>,
        _: u32,
        until: f64,
        out: &mut Vec<(f64, f32)>,
    ) -> bool {
        out.extend((0..8).map(|i| (f64::from(i) * 0.5, f32::from(u8::from(i == 2 || i == 6)))));
        out.retain(|(t, _)| *t <= until);
        true
    }
}

#[test]
fn beats_reach_a_layer_in_a_retimed_group_when_they_are_heard() {
    let key = |s: i64, value: f64| Keyframe {
        time: Rational::new(s, 1).unwrap(),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    for speed in [0.5, 2.0] {
        let context = staged(Vec::new(), LayerGraph::default());
        let mut doc = (*context.document).clone();
        let comp = doc.comp_mut(context.comp.unwrap()).unwrap();
        for s in [1, 3] {
            let at = Rational::new(s, 1).unwrap();
            comp.markers.push(Marker::beat(Uuid::now_v7(), at, 1.0));
        }
        let member = context.layer.unwrap();
        comp.groups.push(LayerGroup {
            id: Uuid::now_v7(),
            name: "Retimed".into(),
            label: 0,
            position: None,
            pass_through: false,
            retime: Some(Property {
                animation: Animation::Keyframed(vec![key(0, 0.0), key(5, 5.0 * speed)]),
                ..Property::fixed(0.0)
            }),
            members: vec![member],
            effects: Vec::new(),
        });
        let comp = comp.clone();
        let context = Arc::new(ExpressionContext {
            document: Arc::new(doc),
            ..(*context).clone()
        });
        for events in [
            beat_trigger::EVENTS_MARKERS,
            beat_trigger::EVENTS_DETECTED,
            beat_trigger::EVENTS_LEVEL,
        ] {
            let mut node = inst("beat_trigger");
            set_choice(&mut node, "events", events);
            let read =
                |port, t: f64| driver_out(&node, port, t * speed, context.clone(), Some(&Knocks));
            let counts = [0.9, 1.0, 2.9, 3.0].map(|t| read("count", t));
            assert_eq!(counts, [0.0, 1.0, 1.0, 2.0], "{events} at {speed}");
            let pulses = [0.9, 1.0, 3.0].map(|t| read("pulse", t));
            assert_eq!(pulses, [0.0, 1.0, 1.0], "{events} at {speed}");
        }
        let layer = comp.layers.iter().find(|l| l.id == member).unwrap();
        let heard = vec![speed, 3.0 * speed];
        assert_eq!(MarkerContext::for_layer(&comp, layer).beats, heard);
        let clocks = GroupClocks::new(&comp);
        let own = clocks.on_clock(&comp, clocks.on(member, 1.0));
        assert_eq!(MarkerContext::for_layer(&own, layer).beats, heard);
        let mut typed = comp.clone();
        typed.duration = crate::time::Duration(Rational::new(4, 1).unwrap());
        typed.beat_grid = Some(crate::markers::BeatGrid {
            by_hand: true,
            ..crate::markers::BeatGrid::new(30.0, Rational::new(1, 1).unwrap())
        });
        assert_eq!(MarkerContext::for_layer(&typed, layer).beats, heard);
        typed
            .markers
            .retain(|m| m.time.0 != Rational::new(3, 1).unwrap());
        assert_eq!(MarkerContext::for_layer(&typed, layer).beats, heard);
    }
}

#[test]
fn a_shutter_in_a_slowed_group_stays_open_to_the_layers_end() {
    let key = |s: i64, value: f64| Keyframe {
        time: Rational::new(s, 1).unwrap(),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    let blur = inst("accumulation_mb");
    let context = staged(vec![blur], LayerGraph::default());
    let doc = (*context.document).clone();
    let mut comp = doc.comp(context.comp.unwrap()).unwrap().clone();
    let member = context.layer.unwrap();
    comp.layers.retain(|l| l.id == member);
    comp.layers[0].out_point = crate::time::CompTime(Rational::new(2, 1).unwrap());
    comp.groups = vec![LayerGroup {
        id: Uuid::now_v7(),
        name: "Slowed".into(),
        label: 0,
        position: None,
        pass_through: false,
        retime: Some(Property {
            animation: Animation::Keyframed(vec![key(0, 0.0), key(8, 4.0)]),
            ..Property::fixed(0.0)
        }),
        members: vec![member],
        effects: Vec::new(),
    }];
    let open = |t: f64| {
        let clocks = GroupClocks::new(&comp);
        let doc = crate::model::Document::new();
        let all = crate::fx::temporal::accumulation_shutter_offsets(&doc, &comp.layers, &clocks, t);
        !all[0].is_empty()
    };
    assert_eq!([1.0, 3.0, 4.5].map(open), [true, true, false]);
}

#[test]
fn a_light_in_a_retimed_group_moves_and_ends_on_the_groups_clock() {
    let key = |s: i64, value: f64| Keyframe {
        time: Rational::new(s, 1).unwrap(),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    let keyed = |keys: Vec<Keyframe>| Property {
        animation: Animation::Keyframed(keys),
        ..Property::fixed(0.0)
    };
    let context = staged(Vec::new(), LayerGraph::default());
    let doc = (*context.document).clone();
    let mut comp = doc.comp(context.comp.unwrap()).unwrap().clone();
    let light = Box::new(crate::model::LightDef::default());
    let mut layer = crate::edits::base_layer(
        "Light".into(),
        crate::model::LayerKind::Light { light },
        Rational::new(2, 1).unwrap(),
        Default::default(),
    );
    layer.transform.position_x = keyed(vec![key(0, 0.0), key(2, 200.0)]);
    let member = layer.id;
    comp.layers = vec![layer];
    comp.groups = vec![LayerGroup {
        id: Uuid::now_v7(),
        name: "Slowed".into(),
        label: 0,
        position: None,
        pass_through: false,
        retime: Some(keyed(vec![key(0, 0.0), key(8, 4.0)])),
        members: vec![member],
        effects: Vec::new(),
    }];
    let doc = Arc::new(doc);
    let lit = |t: f64| {
        let context = crate::model::comp_context(&doc, &comp, t);
        let read = crate::model::context_reader(&context, t);
        let lights = comp.lights_at(t, &read, None, crate::oklab::RGB);
        lights.first().map(|l| l.position.0.round())
    };
    let seen = [1.0, 3.0, 4.0].map(lit);
    assert_eq!(seen, [Some(50.0), Some(150.0), None]);
}

#[test]
fn a_path_read_from_another_layer_moves_on_a_slowed_groups_clock() {
    use crate::fx::effects::clone_to_points::CloneToPoints;
    let key = |s: i64, value: f64| Keyframe {
        time: Rational::new(s, 1).unwrap(),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    let keyed = |keys: Vec<Keyframe>| Property {
        animation: Animation::Keyframed(keys),
        ..Property::fixed(0.0)
    };
    let context = staged(Vec::new(), LayerGraph::default());
    let doc = &*context.document;
    let made = |retime: Option<Property>| {
        let mut comp = doc.comp(context.comp.unwrap()).unwrap().clone();
        let owner = comp.layers[0].clone();
        let mut target = owner.clone();
        target.id = Uuid::from_u128(77);
        target.transform.position_x = keyed(vec![key(0, 0.0), key(4, 400.0)]);
        let mut mask = crate::mask::Mask::ellipse(50.0, 50.0, 40.0, 40.0);
        let small = crate::mask::Mask::ellipse(50.0, 50.0, 10.0, 10.0).path;
        mask.path_keys = [(0, mask.path.clone()), (4, small)]
            .map(|(s, path)| crate::mask::PathKeyframe {
                time: Rational::new(s, 1).unwrap(),
                path,
                interp_in: SideInterp::Linear,
                interp_out: SideInterp::Linear,
            })
            .to_vec();
        target.masks = vec![mask];
        comp.layers = vec![owner.clone(), target.clone()];
        comp.groups = vec![LayerGroup {
            id: Uuid::now_v7(),
            name: "Both".into(),
            label: 0,
            position: None,
            pass_through: false,
            retime,
            members: vec![owner.id, target.id],
            effects: Vec::new(),
        }];
        (comp, owner, target)
    };
    let mut copies = crate::fx::builtins::instantiate("clone_to_points").unwrap();
    for p in &mut copies.params {
        match p.id.as_str() {
            "distribution" => p.value = crate::model::EffectValue::Choice(2),
            "path_layer" => p.value = crate::model::EffectValue::Layer(Some(Uuid::from_u128(77))),
            _ => {}
        }
    }
    let read = |retime: Option<Property>, frame: f64, own: f64| {
        let (comp, owner, target) = made(retime);
        let context = Arc::new(ExpressionContext {
            comp_time: own,
            layer: Some(owner.id),
            ..(*context).clone()
        });
        let path = crate::fx::points::layer_path(&comp, &owner, &target, frame, &context);
        let projection = crate::fx::points::Projection::FLAT;
        let lt = own - owner.start_offset.0.to_f64();
        let stream =
            CloneToPoints::distributed(&copies, &comp, &owner, lt, &context, projection).unwrap();
        let near = |v: f32| (v * 10.0).round();
        let path: Vec<_> = path.points.iter().map(|p| p.map(near)).collect();
        let copies: Vec<_> = stream.position.iter().map(|p| near(p[0])).collect();
        (path, copies)
    };
    let slowed = keyed(vec![key(0, 0.0), key(8, 4.0)]);
    let (path, copies) = read(None, 1.0, 1.0);
    assert!(path.len() > 2 && copies.len() > 1);
    assert_ne!(read(None, 2.0, 2.0).0, path);
    assert_eq!(read(Some(slowed), 2.0, 1.0), (path, copies));
}

#[test]
fn time_effects_on_a_layer_in_a_slowed_group_count_the_groups_frames() {
    let key = |s: i64, value: f64| Keyframe {
        time: Rational::new(s, 1).unwrap(),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    let made = |effect: &str| {
        let context = staged(vec![inst(effect)], LayerGraph::default());
        let doc = (*context.document).clone();
        let mut comp = doc.comp(context.comp.unwrap()).unwrap().clone();
        let member = context.layer.unwrap();
        comp.layers.retain(|l| l.id == member);
        comp.groups = vec![LayerGroup {
            id: Uuid::now_v7(),
            name: "Slowed".into(),
            label: 0,
            position: None,
            pass_through: false,
            retime: Some(Property {
                animation: Animation::Keyframed(vec![key(0, 0.0), key(8, 4.0)]),
                ..Property::fixed(0.0)
            }),
            members: vec![member],
            effects: Vec::new(),
        }];
        comp
    };
    let built_at = |comp: &crate::model::Composition, t: f64| -> Vec<f64> {
        let clocks = GroupClocks::new(comp);
        let layer = &comp.layers[0];
        let moments = crate::fx::follow::times(
            &crate::model::Document::default(),
            comp,
            &clocks,
            layer,
            t,
            t,
        );
        moments
            .iter()
            .map(|m| clocks.local_time_at(layer, m))
            .collect()
    };

    let held = made("posterize_time");
    let clocks = GroupClocks::new(&held);
    for t in [0.5, 1.3, 2.7] {
        let sampled = crate::fx::temporal::posterize_sample_times(&held.layers, &clocks, t)[0];
        let shown = sampled.local_near(&clocks, &held.layers[0], sampled.time, 0.0);
        assert_eq!(built_at(&held, t), vec![shown], "at {t}");
        let mut plain = held.clone();
        plain.groups.clear();
        assert_eq!(built_at(&plain, t * 0.5), vec![shown], "at {t}");
    }

    let slowed = made("echo");
    let mut plain = slowed.clone();
    plain.groups.clear();
    let back = built_at(&slowed, 2.0);
    assert!(!back.is_empty());
    assert_eq!(back, built_at(&plain, 1.0));
}
