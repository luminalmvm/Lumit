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
    for (text, language) in texts {
        let driven = script(text, language);
        let read = |x: Property| {
            let mut null = layer("Null", x);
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
        assert_eq!(read(driven.with_still_lane()), plain, "{text}");
        assert!(plain.iter().all(|v| *v != 10.0), "{text}: {plain:?}");
    }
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

#[test]
fn a_still_lane_leaves_a_keyed_move_alone() {
    use crate::fx::markers::flash_envelope;
    let x = keyed(&[0.0, 100.0, 40.0, -20.0]);
    let y = keyed(&[0.0, 30.0, 90.0, 10.0]);
    let turn = [
        keyed(&[0.0, 170.0]),
        keyed(&[0.0, -60.0]),
        keyed(&[5.0, 5.0]),
    ];
    let red = [keyed(&[1.0, 0.0]), keyed(&[0.0, 1.0]), keyed(&[0.0, 0.0])];
    let hits = keyed(&[1.0, 0.0, 0.8]);
    let still = |p: &Property| p.with_still_lane();
    let group = |x: Property, y: Property, orientation| TransformGroup {
        position_x: x,
        position_y: y,
        orientation,
        motion_path: crate::motion_path::MotionPath::Curved,
        orient: crate::orient::Orient::AlongPath,
        ..TransformGroup::default()
    };
    let plain = group(x.clone(), y.clone(), turn.clone());
    let laned = group(still(&x), still(&y), turn.each_ref().map(still));
    for t in [0.0, 0.25, 0.7, 1.0, 1.6, 2.5, 3.0, 5.0] {
        let read = |p: &Property| p.value_at(t);
        let at = |tr: &TransformGroup| {
            (
                crate::motion_path::position(tr, t, true, &read),
                tr.orientation_at(t, &read),
                crate::orient::flat_turn(tr, t, &read),
            )
        };
        assert_eq!(at(&laned), at(&plain), "{t}");
        let mixed = |channels: [Property; 3]| {
            let mut v = channels.each_ref().map(read);
            crate::oklab::mix_keys(&channels, &mut v, t, crate::oklab::OKLAB);
            v
        };
        assert_eq!(mixed(red.each_ref().map(still)), mixed(red.clone()), "{t}");
        assert_eq!(
            flash_envelope(&still(&hits), t, 0.12),
            flash_envelope(&hits, t, 0.12),
            "{t}"
        );
        assert_eq!(still(&x).mean_rate(0.0, t, 7.0), x.mean_rate(0.0, t, 7.0));
        let steady = Property::fixed(3.0);
        assert_eq!(still(&steady).mean_rate(0.0, t, 7.0), 7.0);
    }
}
