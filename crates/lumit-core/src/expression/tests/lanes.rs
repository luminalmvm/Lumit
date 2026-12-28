use super::*;
use crate::anim::{Animation, Keyframe, Property, SideInterp};
use crate::model::{context_reader, Layer, TransformGroup};
use crate::time::Rational;

fn keyed(values: &[f64]) -> Property {
    let key = |(value, seconds): (&f64, i64)| Keyframe {
        time: Rational::new(seconds, 1).unwrap(),
        value: *value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    Property {
        animation: Animation::Keyframed(values.iter().zip(0..).map(key).collect()),
        ..Property::fixed(0.0)
    }
}

fn script(text: &str, language: Language) -> Property {
    let mut p = Property::fixed(10.0);
    p.set_animation(Animation::Expression(text.into()));
    p.set_expression_language(language);
    p
}

fn layer(name: &str, x: Property) -> Layer {
    let mut layer = driven_layer(name, "0");
    layer.transform.position_x = x;
    layer
}

fn on(doc: &Arc<Document>, comp: Uuid, layer: Uuid, t: f64) -> Arc<ExpressionContext> {
    Arc::new(ExpressionContext {
        document: doc.clone(),
        comp: Some(comp),
        layer: Some(layer),
        comp_time: t,
        ..ExpressionContext::detached()
    })
}

#[test]
fn a_still_lane_leaves_an_expression_as_every_reader_had_it() {
    let texts = [
        ("wiggle(2, 80) + index", Language::JavaScript),
        ("thisLayer.name.length * time", Language::JavaScript),
        ("time * 100.0 + cut_in", Language::Rhai),
    ];
    let mut moved = Vec::new();
    for (text, language) in texts {
        let driven = script(text, language);
        let read = |x: Property| {
            let mut null = layer("Null", x);
            null.id = Uuid::from_u128(1);
            null.start_offset.0 = Rational::new(2, 1).unwrap();
            let mut child = layer("Child", Property::fixed(5.0));
            child.parent = Some(null.id);
            let looks = |text| layer("Reader", script(text, Language::JavaScript));
            let layers = vec![
                null,
                child,
                looks("thisComp.layer('Null').transform.position[0]"),
                looks("thisComp.layer('Child').toComp([0, 0])[0]"),
                layer("Rhai", script("layer(\"Null\").x", Language::Rhai)),
            ];
            let (doc, comp) = doc_with(layers);
            let context = Arc::new(ExpressionContext {
                layer: None,
                ..(*on(&doc, comp, Uuid::nil(), 3.0)).clone()
            });
            let placed = context_reader(&context, 3.0);
            let layers = &doc.comp(comp).unwrap().layers;
            let mut out = vec![placed(&layers[0], &layers[0].transform.position_x)];
            for reader in &layers[2..] {
                let own = on(&doc, comp, reader.id, 3.0);
                let _on = OnLayer::at(own.clone(), 3.0);
                out.push(reader.transform.position_x.value_at_with_context(3.0, own));
            }
            out
        };
        let plain = read(driven.clone());
        assert!(plain.iter().all(|v| *v != 10.0), "{text}: {plain:?}");
        for (i, (laned, plain)) in read(driven.with_still_lane()).iter().zip(plain).enumerate() {
            if *laned != plain {
                moved.push((text, i));
            }
        }
    }
    assert!(moved.is_empty(), "{moved:?}");
}

#[test]
fn an_expression_with_a_lane_that_reads_its_own_property_comes_back() {
    let look = "transform.position[0] + 1";
    let base = script(look, Language::JavaScript).with_still_lane();
    let mut on_lane = Property::fixed(10.0).with_still_lane();
    let Animation::Layered(stack) = &mut on_lane.animation else {
        unreachable!()
    };
    stack.lanes[0].value = script(look, Language::JavaScript);
    let mut turned = Property::fixed(3.0).with_still_lane();
    let Animation::Layered(stack) = &mut turned.animation else {
        unreachable!()
    };
    stack.lanes[0].value = script("transform.rotation + 1", Language::JavaScript);
    let mut both = layer("Each other", turned);
    both.transform.rotation = on_lane.clone();
    let layers = vec![layer("Base", base), layer("Lane", on_lane), both];
    let (doc, comp) = doc_with(layers);
    let read = |i: usize| {
        let layer = &doc.comp(comp).unwrap().layers[i];
        let _on = OnLayer::at(on(&doc, comp, layer.id, 1.0), 1.0);
        layer.transform.position_x.value_at(1.0)
    };
    assert_eq!((read(0), read(1)), (11.0, 21.0));
    assert!(read(2).is_finite());
}

const TIMES: [f64; 8] = [0.0, 0.25, 0.7, 1.0, 1.6, 2.5, 3.0, 5.0];

fn moving(still: bool) -> TransformGroup {
    let lane = |p: Property| if still { p.with_still_lane() } else { p };
    TransformGroup {
        position_x: lane(keyed(&[0.0, 100.0, 40.0, -20.0])),
        position_y: lane(keyed(&[0.0, 30.0, 90.0, 10.0])),
        orientation: [&[0.0, 170.0][..], &[0.0, -60.0], &[5.0, 5.0]].map(|v| lane(keyed(v))),
        rotation_x: lane(keyed(&[10.0, 80.0])),
        rotation: lane(Property::fixed(30.0)),
        motion_path: crate::motion_path::MotionPath::Curved,
        orient: crate::orient::Orient::AlongPath,
        ..TransformGroup::default()
    }
}

#[test]
fn a_still_lane_leaves_a_curved_path_alone() {
    let read = |still| {
        TIMES.map(|t| crate::motion_path::position(&moving(still), t, true, &|p| p.value_at(t)))
    };
    assert_eq!(read(true), read(false));
}

#[test]
fn a_still_lane_leaves_a_turn_along_the_path_alone() {
    let read =
        |still| TIMES.map(|t| crate::orient::flat_turn(&moving(still), t, &|p| p.value_at(t)));
    assert_eq!(read(true), read(false));
}

#[test]
fn a_still_lane_leaves_a_keyed_orientation_alone() {
    let read = |still| TIMES.map(|t| moving(still).orientation_at(t, &|p| p.value_at(t)));
    assert_eq!(read(true), read(false));
}

#[test]
fn a_key_on_one_orientation_angle_keeps_the_lanes_of_the_others() {
    use crate::model::TransformProp::OrientationX;
    let read = |still| {
        let mut tr = moving(still);
        let Animation::Keyframed(mut keys) = keyed(&[0.0, 170.0, 90.0]).animation else {
            unreachable!()
        };
        keys.remove(0);
        tr.set_orientation_angle(OrientationX, Animation::Keyframed(keys));
        let laned = |p: &Property| matches!(p.animation, Animation::Layered(_));
        assert_eq!(tr.orientation[1..].iter().all(laned), still);
        TIMES.map(|t| tr.orientation_at(t, &|p| p.value_at(t)))
    };
    assert_eq!(read(true), read(false));
}

#[test]
fn a_lane_keeps_its_move_when_the_rotation_order_changes() {
    let read = |still: bool| {
        let mut tr = moving(still);
        if still {
            let swap = |p: &mut Property| {
                let Animation::Layered(stack) = &mut p.animation else {
                    unreachable!()
                };
                let base = std::mem::replace(&mut stack.base, Animation::Static(0.0));
                stack.lanes[0].value.animation = base;
            };
            swap(&mut tr.rotation_x);
        }
        let rows = tr.rotations_in_order(!tr.after_effects_order).unwrap();
        rows.into_iter()
            .map(|(_, animation)| {
                [0.0, 0.5, 1.0].map(|t| {
                    let p = Property {
                        animation: animation.clone(),
                        ..Property::fixed(0.0)
                    };
                    p.value_at(t)
                })
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(read(true), read(false));
}

#[test]
fn a_still_lane_leaves_keyed_colours_and_flashes_alone() {
    let red = [keyed(&[1.0, 0.0]), keyed(&[0.0, 1.0]), keyed(&[0.0, 0.0])];
    let hits = keyed(&[1.0, 0.0, 0.8]);
    let mixed = |channels: [Property; 3]| {
        TIMES.map(|t| {
            let mut v = channels.each_ref().map(|p| p.value_at(t));
            crate::oklab::mix_keys(&channels, &mut v, t, crate::oklab::OKLAB);
            v
        })
    };
    let flash = |p: &Property| TIMES.map(|t| crate::fx::markers::flash_envelope(p, t, 0.12));
    let still = |p: &Property| p.with_still_lane();
    let same = [
        mixed(red.each_ref().map(still)) == mixed(red.clone()),
        flash(&still(&hits)) == flash(&hits),
    ];
    assert_eq!(same, [true, true]);
}
