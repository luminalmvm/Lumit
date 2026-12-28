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

    let read = |still: bool| {
        let mut tr = moving(false);
        tr.orientation[2] = script("time * 40.0", Language::Rhai);
        if still {
            tr.orientation = tr.orientation.map(|p| p.with_still_lane());
        }
        TIMES.map(|t| tr.orientation_at(t, &|p| p.value_at(t)))
    };
    assert!(read(false)[0].2 != read(false)[1].2);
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
            let read = |p: &Property| p.value_at(t);
            let mut v = channels.each_ref().map(read);
            crate::oklab::mix_keys(&channels, &mut v, t, crate::oklab::OKLAB, &read);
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

fn eased(values: &[f64], ease: SideInterp) -> Property {
    let mut p = keyed(values);
    let Animation::Keyframed(keys) = &mut p.animation else {
        unreachable!()
    };
    for key in keys {
        (key.interp_in, key.interp_out) = (ease, ease);
    }
    p
}

const SLOW: SideInterp = SideInterp::Bezier {
    speed: 0.0,
    influence: 0.8,
};

fn under(base: &Property, value: Property, enabled: bool) -> Property {
    let mut p = base.with_still_lane();
    let Animation::Layered(stack) = &mut p.animation else {
        unreachable!()
    };
    (stack.lanes[0].value, stack.lanes[0].enabled) = (value, enabled);
    p
}

#[test]
fn a_lane_that_gives_nothing_changes_nothing_at_any_weight() {
    use crate::anim::lanes::Blend;
    for (blend, value) in [(Blend::Additive, 0.0), (Blend::Multiply, 100.0)] {
        for weight in [1.0, 7.0, 33.0, 64.5, 99.0] {
            for number in [0.1, 1.0 / 3.0, -47.31, 1920.7] {
                let mut p = Property::fixed(number).with_still_lane();
                let Animation::Layered(stack) = &mut p.animation else {
                    unreachable!()
                };
                let lane = &mut stack.lanes[0];
                lane.blend = blend;
                lane.value = Property::fixed(value);
                lane.weight = Property::fixed(weight);
                assert_eq!(p.value_at(0.0), number, "{blend:?} at {weight}");
            }
        }
    }
}

#[test]
fn an_expression_beside_a_keyed_colour_leaves_its_blend_alone() {
    let red = [keyed(&[1.0, 0.0]), keyed(&[0.0, 1.0]), keyed(&[0.0, 0.0])];
    let mix = |channels: &[Property]| {
        let read = |p: &Property| p.value_at(0.5);
        let mut v: Vec<f64> = channels.iter().map(read).collect();
        let mixed = crate::oklab::mix_keys(channels, &mut v, 0.5, crate::oklab::OKLAB, &read);
        (mixed, v[..3].to_vec())
    };
    let plain = mix(&red);
    assert!(plain.0);
    let [r, g, b] = red.clone();
    let fading = [r, g, b, script("time", Language::JavaScript)];
    assert_eq!(mix(&fading), plain);
    let [r, g, b] = red;
    let nothing = script("0", Language::JavaScript);
    assert_eq!(mix(&[under(&r, nothing, true), g, b]), plain);
}

fn rectangle(row: &str, value: &Property) -> crate::model::LayerKind {
    use crate::shape::{modifier::ShapeEntry, ShapeItem};
    let path = crate::mask::Mask::rectangle(0.0, 0.0, 1.0, 1.0).path;
    let mut item = ShapeItem::filled("Rectangle", path, crate::model::LinearColour([1.0; 4]));
    let mut made = serde_json::json!({
        "kind": 0, "position_x": 0.0, "position_y": 0.0, "width": 100.0, "height": 100.0,
    });
    made[row] = serde_json::to_value(value).unwrap();
    item.primitive = serde_json::from_value(made).unwrap();
    crate::model::LayerKind::Shape {
        contents: vec![ShapeEntry::Item(item)],
    }
}

fn boxed(art: Property, start: i64) -> Layer {
    let mut layer = layer("Box", Property::fixed(300.0));
    layer.start_offset.0 = Rational::new(start, 1).unwrap();
    layer.kind = rectangle("position_x", &art);
    layer
}

#[test]
fn particles_and_paths_meet_a_shape_where_its_art_is_drawn() {
    use crate::fx::points::{layer_path, stepped::collider::Collider};
    let still = || Property::fixed(0.0);
    for (row, text) in [("width", "100 + time * 100"), ("position_x", "time * 100")] {
        for (start, language) in [(1, Language::JavaScript), (0, Language::Rhai)] {
            let text = match language {
                Language::Rhai => text.replace("100", "100.0"),
                Language::JavaScript => text.into(),
            };
            let mut shape = boxed(still(), start);
            shape.kind = rectangle(row, &script(&text, language));
            let (doc, comp) = doc_with(vec![layer("Owner", still()), shape]);
            let c = doc.comp(comp).unwrap();
            let (owner, shape) = (&c.layers[0], &c.layers[1]);
            let art = |t: f64| 100.0 + if row == "width" { t * 100.0 } else { 0.0 };
            let head = start as f64;
            for t in [head, 4.0] {
                let left = match row {
                    "width" => 300.0 - (art(t) - art(head)) * 0.5,
                    _ => 300.0 + (t - head) * 100.0,
                };
                let want = [left, left + art(t)];
                let context = on(&doc, comp, owner.id, t);
                let hit = Collider::of_in_3d(&doc, c, owner, shape, t, &context);
                let path = layer_path(c, owner, shape, t, &context);
                let edges: Vec<[f32; 2]> = hit.edges().iter().flatten().copied().collect();
                for points in [&edges, &path.points] {
                    let across = points.iter().map(|p| f64::from(p[0]));
                    let seen = [
                        across.clone().fold(f64::INFINITY, f64::min),
                        across.fold(f64::NEG_INFINITY, f64::max),
                    ];
                    let near = (0..2).all(|i| (seen[i] - want[i]).abs() < 0.01);
                    assert!(near, "{row} from {start} at {t}: {seen:?}, not {want:?}");
                }
            }
        }
    }
}

#[test]
fn a_force_on_a_shape_whose_art_moves_names_that_art() {
    use crate::fx::{builtins::instantiate, points::stepped::sim::definition};
    let e = instantiate("particulate").unwrap();
    let still = || Property::fixed(0.0);
    let (doc, comp) = doc_with(vec![layer("Emitter", still()), boxed(still(), 0)]);
    let mut c = crate::model::Composition::clone(doc.comp(comp).unwrap());
    c.layers[1].effects = vec![instantiate("force").unwrap()];
    let mut name = |art: Property| {
        c.layers[1].kind = rectangle("position_x", &art);
        definition(&doc, &c, &c.layers[0], &e)
    };
    assert_eq!(name(still()), name(Property::fixed(5.0)));
    assert_ne!(name(keyed(&[0.0, 50.0])), name(keyed(&[0.0, 90.0])));
    let script = |text| script(text, Language::JavaScript);
    assert_ne!(name(script("time * 50")), name(script("time * 90")));
}

#[test]
fn a_script_follows_a_shape_whose_art_moves_by_expression() {
    for (art, language) in [
        ("time * 100", Language::JavaScript),
        ("time * 100.0", Language::Rhai),
        (
            "thisComp.layer('Rail').transform.position[0]",
            Language::JavaScript,
        ),
    ] {
        let rail = layer("Rail", script("time * 100", Language::JavaScript));
        let shape = boxed(script(art, language), 1);
        let js = |text| layer("Reader", script(text, Language::JavaScript));
        let layers = vec![
            js("thisComp.layer('Box').toComp([0, 0])[0]"),
            js("thisComp.layer('Box').toWorld([0, 0])[0]"),
            js("-thisComp.layer('Box').fromComp([0, 0])[0]"),
            layer(
                "Rhai",
                script("layer(\"Box\").to_comp([0.0, 0.0])[0]", Language::Rhai),
            ),
            rail,
            shape,
        ];
        let (doc, comp) = doc_with(layers);
        for i in 0..4 {
            let reader = &doc.comp(comp).unwrap().layers[i];
            let read = |t: f64| {
                let own = on(&doc, comp, reader.id, t);
                let _on = OnLayer::at(own.clone(), t);
                reader.transform.position_x.value_at_with_context(t, own)
            };
            assert!((read(3.0) - read(1.0) - 200.0).abs() < 1e-3, "{art}: {i}");
        }
    }
}

#[test]
fn art_placed_by_where_its_own_layer_is_comes_back() {
    let look = script("thisLayer.toComp([0, 0])[0] + 1", Language::JavaScript);
    let (doc, comp) = doc_with(vec![boxed(look, 0)]);
    let layer = &doc.comp(comp).unwrap().layers[0];
    let _on = OnLayer::at(on(&doc, comp, layer.id, 1.0), 1.0);
    assert!(crate::model::art_shift(layer, 1.0).0.is_finite());
}

#[test]
fn rhai_expressions_that_read_each_other_through_lanes_stop() {
    let look = |name: &str| {
        let text = format!("layer(\"{name}\").x + 1.0");
        let value = script(&text, Language::Rhai);
        under(&value, value.clone(), true)
    };
    let layers = vec![layer("A", look("B")), layer("B", look("A"))];
    let (doc, comp) = doc_with(layers);
    let layer = &doc.comp(comp).unwrap().layers[0];
    let own = on(&doc, comp, layer.id, 1.0);
    let x = &layer.transform.position_x;
    assert!(x.value_at_with_context(1.0, own).is_finite());
}

#[test]
fn a_still_lane_leaves_a_speed_by_expression_and_what_it_runs_to() {
    let script = |text| script(text, Language::JavaScript);
    let (plain, keys) = (script("50 + time * 50"), keyed(&[50.0, 150.0, 20.0]));
    let mut at = ExpressionContext::detached();
    at.comp_time = 2.0;
    let _on = OnLayer::at(Arc::new(at), 2.0);
    assert_eq!(plain.run(2.0), 300.0);
    assert_eq!(plain.with_still_lane().run(2.0), 300.0);
    assert!(keys.adds_up());
    let laned = under(&keys, script("0"), true);
    assert_eq!(
        laned.mean_rate(0.0, 2.0, 0.0),
        keys.mean_rate(0.0, 2.0, 0.0)
    );
}

#[test]
fn keys_that_add_nothing_make_no_hits() {
    let hits = keyed(&[1.0, 0.0, 0.8]);
    let flash = |p: &Property| {
        let mut e = crate::fx::builtins::instantiate("flash").unwrap();
        for row in e.params.iter_mut().filter(|row| row.id == "trigger") {
            row.value = crate::model::EffectValue::Float(p.clone());
        }
        TIMES.map(|t| crate::fx::markers::manual_flash(&e, t, &|_| None))
    };
    let mut ones = keyed(&[1.0, 1.0, 1.0]);
    let zeros = keyed(&[0.0, 0.0, 0.0]);
    let plain = flash(&hits);
    assert_eq!(flash(&under(&hits, zeros.clone(), true)), plain);
    assert_eq!(flash(&under(&hits, ones.clone(), false)), plain);
    let nothing = script("0", Language::JavaScript);
    assert_eq!(flash(&under(&hits, nothing, true)), plain);
    assert_eq!(
        flash(&under(&Property::fixed(0.3), zeros, true)),
        [0.3; TIMES.len()]
    );
    let Animation::Keyframed(keys) = &mut ones.animation else {
        unreachable!()
    };
    keys.remove(0);
    let added = flash(&under(&hits, ones, true));
    assert_eq!((added[0], added[3]), (1.0, 1.0));
    assert!(plain[3] < 0.01);
}

#[test]
fn a_lane_leaves_an_old_shake_its_lowest_key() {
    let mut old = crate::fx::builtins::instantiate("shake").unwrap();
    old.effect.version = 2;
    let shake = |p: Property| {
        let mut e = old.clone();
        for row in e.params.iter_mut().filter(|row| row.id == "amplitude") {
            row.value = crate::model::EffectValue::Float(p.clone());
        }
        let none = crate::fx::markers::MarkerContext::NONE;
        [0.02, 0.5, 1.0].map(|t| {
            let context = Arc::new(ExpressionContext::detached());
            let ops = crate::fx::resolved::resolve_stack(
                std::slice::from_ref(&e),
                t,
                1000.0,
                1.0,
                &none,
                context,
            );
            let params = ops.get(0).unwrap().params;
            params
                .iter()
                .map(|(_, v)| format!("{v:?}"))
                .collect::<Vec<_>>()
        })
    };
    let fade = keyed(&[0.0, 30.0]);
    let mut early = keyed(&[0.0]);
    let Animation::Keyframed(keys) = &mut early.animation else {
        unreachable!()
    };
    keys[0].time = Rational::new(1, 100).unwrap();
    assert_eq!(shake(under(&fade, early, true)), shake(fade.clone()));
    assert_eq!(shake(under(&fade, keyed(&[5.0, 9.0]), false)), shake(fade));
}

#[test]
fn a_changed_rotation_order_keeps_holds_and_eases_under_lanes() {
    let turned = |x: Property, z: Property| {
        let mut tr = moving(false);
        (tr.rotation_x, tr.rotation) = (x, z);
        let rows = tr.rotations_in_order(!tr.after_effects_order).unwrap();
        let rows = rows.into_iter().map(|(_, animation)| Property {
            animation,
            ..Property::fixed(0.0)
        });
        rows.map(|p| TIMES.map(|t| p.value_at(t)))
            .collect::<Vec<_>>()
    };
    let still = Property::fixed(30.0);
    let snap = eased(&[0.0, 90.0], SideInterp::Hold);
    let held = turned(
        under(&Property::fixed(0.0), snap.clone(), true),
        still.clone(),
    );
    assert_eq!(held, turned(snap.clone(), still.clone()));
    assert_eq!(held[0][2], held[0][0]);
    let slow = eased(&[10.0, 80.0, 20.0], SLOW);
    let plain = turned(slow.clone(), still.clone());
    let mut between = keyed(&[0.0, 0.0]);
    let Animation::Keyframed(keys) = &mut between.animation else {
        unreachable!()
    };
    keys[0].time = Rational::new(1, 2).unwrap();
    assert_eq!(turned(under(&slow, between, true), still.clone()), plain);
    assert_eq!(turned(under(&slow, snap, false), still.clone()), plain);
    let flat = eased(&[10.0, 80.0, 20.0], SLOW);
    let mut added = keyed(&[0.0, 0.0, 6.0]);
    let Animation::Keyframed(keys) = &mut added.animation else {
        unreachable!()
    };
    keys[1].time = Rational::new(3, 2).unwrap();
    let laned = turned(under(&flat, added, true), Property::fixed(0.0));
    let alone = turned(flat, Property::fixed(0.0));
    for i in [1, 2] {
        assert!((laned[0][i] - alone[0][i]).abs() < 1e-6, "{laned:?}");
    }
}

#[test]
fn a_still_lane_leaves_a_held_path_straight() {
    use crate::motion_path::{trace, MotionPath};
    let line = |laned: bool| {
        let lane = |p: Property| if laned { p.with_still_lane() } else { p };
        let mut moving = layer("Moving", lane(eased(&[0.0, 90.0, 10.0], SideInterp::Hold)));
        moving.transform.position_y = lane(keyed(&[0.0, 40.0, 300.0]));
        moving.transform.motion_path = MotionPath::Curved;
        moving.id = Uuid::from_u128(1);
        let owner = layer("Owner", Property::fixed(0.0));
        let (doc, comp) = doc_with(vec![moving, owner]);
        let comp = doc.comp(comp).unwrap();
        let context = on(&doc, comp.id, comp.layers[1].id, 0.0);
        trace(comp, &comp.layers[1], &comp.layers[0], &context)
    };
    assert_eq!(line(false).len(), 3);
    assert_eq!(line(true), line(false));
}

#[test]
fn a_still_lane_leaves_a_retime_by_expression_on_its_clock() {
    use crate::sequence::placement;
    let shown = |map: Property| {
        let mut clip = crate::sequence::Clip::new(
            crate::sequence::ClipSource::Comp(Uuid::from_u128(2)),
            Rational::ZERO,
            Rational::new(4, 1).unwrap(),
            Rational::new(5, 1).unwrap(),
            Rational::new(4, 1).unwrap(),
        );
        placement::set_retime_map(&mut clip, map).unwrap();
        [5.0, 6.5].map(|t| clip.source_time(t))
    };
    let twice = script("time * 2", Language::JavaScript);
    assert_eq!(shown(twice.clone()), [10.0, 13.0]);
    assert_eq!(shown(twice.with_still_lane()), [10.0, 13.0]);
    let keys = keyed(&[0.0, 2.0, 1.0]);
    let nothing = script("0", Language::JavaScript);
    assert_eq!(shown(under(&keys, nothing, true)), shown(keys));
}
