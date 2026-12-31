use super::*;

#[test]
fn choosing_the_active_camera_changes_a_collapsed_precomps_key() {
    let mut nested = comp_with(vec![text_layer("title", 0.0, 10.0, 0.0)]);
    nested.layers[0].switches.three_d = true;
    let camera = lumit_core::edits::fresh_camera(&nested, "eye".into(), None);
    let id = camera.id;
    nested.layers.push(camera);
    let mut outer = comp_with(vec![precomp_layer(nested.id)]);
    outer.layers[0].switches.collapse = true;
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Composition(nested.into()));
    let collapsed = key(&doc, &outer, 1.0);
    lumit_core::precomp_camera::set(&mut outer.layers[0], Some(id));
    assert_ne!(collapsed, key(&doc, &outer, 1.0));
    lumit_core::precomp_camera::set(&mut outer.layers[0], Some(Uuid::now_v7()));
    assert_eq!(collapsed, key(&doc, &outer, 1.0));
}

#[test]
fn a_temporal_effect_on_a_precomp_or_an_adjustment_keys_its_neighbours() {
    let mut doc = Document::new();
    let key_at = |time: i64, value: f64| Keyframe {
        time: Rational::new(time, 1).unwrap(),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    let mut mover = text_layer("inner", 0.0, 10.0, 0.0);
    mover.transform.position_x = Property {
        animation: Animation::Keyframed(vec![key_at(0, 0.0), key_at(5, 0.0), key_at(10, 1000.0)]),
        extra: serde_json::Map::new(),
    };
    let blur = || lumit_core::fx::builtins::instantiate("motion_blur").unwrap();

    let nested = comp_with(vec![mover.clone()]);
    let mut pre = precomp_layer(nested.id);
    pre.effects.push(blur());
    doc.items.push(ProjectItem::Composition(nested.into()));
    let mut adjust = text_layer("", 0.0, 10.0, 0.0);
    adjust.kind = LayerKind::Adjustment;
    adjust.effects.push(blur());

    for comp in [comp_with(vec![pre]), comp_with(vec![adjust, mover])] {
        assert_ne!(
            key(&doc, &comp, 4.0),
            key(&doc, &comp, 5.0),
            "one picture now, another next: two names"
        );
        assert_eq!(
            key(&doc, &comp, 3.0),
            key(&doc, &comp, 4.0),
            "and a still stretch keeps one name"
        );
    }

    use lumit_core::sequence::{Clip, ClipSource};
    let (a, b) = (Uuid::now_v7(), Uuid::now_v7());
    let r = |n| Rational::new(n, 1).unwrap();
    let clip = |item, at| Clip::new(ClipSource::Footage(item), r(0), r(2), r(at), r(2));
    let mut cut = text_layer("", 0.0, 10.0, 0.0);
    cut.kind = LayerKind::Sequence {
        clips: vec![clip(a, 0), clip(a, 2), clip(b, 4)].into(),
    };
    cut.effects.push(blur());
    let mut comp = comp_with(vec![cut]);
    comp.frame_rate = lumit_core::time::FrameRate::new(4, 1).unwrap();
    assert_ne!(
        key(&doc, &comp, 1.75),
        key(&doc, &comp, 3.75),
        "the same frame before two different clips: two names"
    );
    assert_eq!(
        key(&doc, &comp, 0.0),
        key(&doc, &comp, 2.0),
        "and the same frame before the same one keeps one name"
    );
}

#[test]
fn accumulation_on_a_precomp_keys_the_moments_its_shutter_reads() {
    let mut doc = Document::new();
    let still = text_layer("still", 0.0, 10.0, 0.0);
    let late = text_layer("late", 5.0, 10.0, 0.0);
    let nested = comp_with(vec![late, still]);
    let mut pre = precomp_layer(nested.id);
    doc.items.push(ProjectItem::Composition(nested.into()));
    let frame = |comp: &Composition, n: i64| key(&doc, comp, n as f64 / comp.frame_rate.fps());
    let plain = comp_with(vec![pre.clone()]);
    let last = (5.0 * plain.frame_rate.fps()) as i64 - 1;
    assert_eq!(frame(&plain, last), frame(&plain, last - 9));

    let mut shutter = lumit_core::fx::builtins::instantiate("accumulation_mb").unwrap();
    for p in &mut shutter.params {
        if p.id == "shutter_angle" {
            p.value = lumit_core::model::EffectValue::Float(Property::fixed(720.0));
        }
    }
    pre.effects.push(shutter);
    let blurred = comp_with(vec![pre]);
    assert_ne!(
        frame(&blurred, last),
        frame(&blurred, last - 9),
        "the shutter reaches the layer that comes in on the next frame"
    );
    assert_eq!(frame(&blurred, last - 8), frame(&blurred, last - 9));
}

#[test]
fn accumulation_on_a_precomp_keys_the_motion_blur_it_forces_inside() {
    let key_at = |time: i64, value: f64| Keyframe {
        time: Rational::new(time, 1).unwrap(),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    let mut mover = text_layer("inner", 0.0, 10.0, 0.0);
    mover.transform.position_x = Property {
        animation: Animation::Keyframed(vec![key_at(0, 0.0), key_at(5, 0.0), key_at(10, 1000.0)]),
        extra: serde_json::Map::new(),
    };
    let nested = comp_with(vec![mover]);
    let id = nested.id;
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Composition(nested.into()));
    let same = |force: bool| {
        let mut shutter = lumit_core::fx::builtins::instantiate("accumulation_mb").unwrap();
        for p in &mut shutter.params {
            match p.id.as_str() {
                "shutter_angle" => {
                    p.value = lumit_core::model::EffectValue::Float(Property::fixed(720.0));
                }
                "force_all" => p.value = lumit_core::model::EffectValue::Bool(force),
                _ => {}
            }
        }
        let mut pre = precomp_layer(id);
        pre.effects.push(shutter);
        let comp = comp_with(vec![pre]);
        let fps = comp.frame_rate.fps();
        key(&doc, &comp, 5.0 - 2.0 / fps) == key(&doc, &comp, 5.0 - 10.0 / fps)
    };
    assert!(same(false));
    assert!(!same(true), "the forced blur reaches the movement");
}

#[test]
fn accumulation_on_a_precomp_keys_the_mix_of_footage_frames_inside_it() {
    struct Clip;
    impl SourceStamper for Clip {
        fn stamp(&self, _: Uuid, lt: f64, _: bool) -> Option<(String, u64)> {
            Some(("clip".into(), (lt * 10.0).round().clamp(0.0, 99.0) as u64))
        }
        fn source_fps(&self, _: Uuid) -> Option<f64> {
            Some(10.0)
        }
    }
    let mut footage = text_layer("", 0.0, 10.0, 0.0);
    footage.kind = LayerKind::Footage {
        item: Uuid::now_v7(),
    };
    footage.retime = Some(linear_retime(&[(0.0, 0.0), (10.0, 1.0)]));
    let nested = comp_with(vec![footage]);
    let mut pre = precomp_layer(nested.id);
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Composition(nested.into()));
    let doc = Arc::new(doc);
    let named = |comp: &Composition, t: f64| {
        comp_frame_key(&doc, comp, t, Quality::default(), &Clip).expect("named")
    };
    let plain = comp_with(vec![pre.clone()]);
    assert_eq!(named(&plain, 2.1), named(&plain, 2.3));
    pre.effects
        .push(lumit_core::fx::builtins::instantiate("accumulation_mb").unwrap());
    let blurred = comp_with(vec![pre]);
    assert_ne!(named(&blurred, 2.1), named(&blurred, 2.3));
}

#[test]
fn a_repeated_frame_and_a_held_one_have_two_names_under_motion_blur() {
    let mut clip = text_layer("", 0.0, 10.0, 0.0);
    clip.kind = LayerKind::Footage {
        item: Uuid::now_v7(),
    };
    clip.retime = Some(linear_retime(&[(0.0, 0.0), (4.0, 0.004), (8.0, 0.004)]));
    let nested = comp_with(vec![clip.clone()]);
    let mut doc = Document::new();
    let pre = precomp_layer(nested.id);
    doc.items.push(ProjectItem::Composition(nested.into()));
    let mut adjust = text_layer("", 0.0, 10.0, 0.0);
    adjust.kind = LayerKind::Adjustment;
    for name in ["motion_blur", "datamosh"] {
        let wear = |mut l: Layer| {
            let effect = lumit_core::fx::builtins::instantiate(name).unwrap();
            l.effects.push(effect);
            l
        };
        let worn = [
            vec![wear(clip.clone())],
            vec![wear(pre.clone())],
            vec![wear(adjust.clone()), clip.clone()],
            vec![wear(adjust.clone()), pre.clone()],
        ];
        for (which, layers) in worn.into_iter().enumerate() {
            let mut comp = comp_with(layers);
            let (moving, held) = (key(&doc, &comp, 2.0), key(&doc, &comp, 6.0));
            assert_ne!(moving, held, "{name}, set-up {which}");
            assert_eq!(moving, key(&doc, &comp, 3.0));
            comp.layers[0].effects.clear();
            assert_eq!(key(&doc, &comp, 2.0), key(&doc, &comp, 6.0));
        }
    }
}
