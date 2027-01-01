use super::parent_placement_tests::{comp, layer};
use super::*;
use lumit_core::anim::lanes::{Blend, Lane, Stack};
use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
use lumit_core::camera_options::CameraOptions;
use lumit_core::model::*;
use lumit_core::time::Rational;

fn lane(blend: Blend, value: Property) -> Lane {
    Lane {
        id: uuid::Uuid::now_v7(),
        name: String::new(),
        enabled: true,
        linked: false,
        blend,
        value,
        weight: Property::fixed(100.0),
    }
}

fn off(value: f64) -> Lane {
    Lane {
        enabled: false,
        ..lane(Blend::Additive, Property::fixed(value))
    }
}

fn laned(base: Property, value: Property) -> Property {
    stacked(base, vec![lane(Blend::Additive, value)])
}

fn stacked(base: Property, lanes: Vec<Lane>) -> Property {
    let stack = Stack {
        base: base.animation,
        lanes,
    };
    Property {
        animation: Animation::Layered(Box::new(stack)),
        extra: base.extra,
    }
}

fn keyed(values: &[f64], side: SideInterp) -> Property {
    let key = |(value, second): (&f64, i64)| Keyframe {
        time: Rational::new(second, 1).unwrap(),
        value: *value,
        interp_in: side,
        interp_out: side,
    };
    Property {
        animation: Animation::Keyframed(values.iter().zip(0..).map(key).collect()),
        ..Property::zero()
    }
}

const MOMENTS: [f64; 8] = [0.0, 0.3, 0.8, 1.0, 1.4, 1.9, 2.0, 3.0];

type Seen = [(f64, f64, f64); 8];

fn carried(parent: &Layer, child: &Layer) -> (Layer, [Seen; 2]) {
    carried_at(1.0, parent, child)
}

fn carried_at(playhead: f64, parent: &Layer, child: &Layer) -> (Layer, [Seen; 2]) {
    let place = |layer: &Layer| {
        let c = comp(vec![parent.clone(), layer.clone()]);
        MOMENTS.map(|t| {
            let read = |_: &Layer, p: &Property| p.value_at_comp_time(t, t);
            layer_space(&c, layer, t, &read, None).point((30.0, 20.0, 10.0))
        })
    };
    let before = place(child);
    let mut child = child.clone();
    let c = comp(vec![parent.clone(), child.clone()]);
    let context = Arc::new(ExpressionContext {
        comp_time: playhead,
        ..ExpressionContext::detached()
    });
    for (prop, animation) in reparented(&c, &child, Some(parent.id), playhead, context) {
        child.prop_mut(prop).unwrap().animation = animation;
    }
    child.parent = Some(parent.id);
    let after = place(&child);
    (child, [before, after])
}

fn gap(a: (f64, f64, f64), b: (f64, f64, f64)) -> f64 {
    (a.0 - b.0).abs() + (a.1 - b.1).abs() + (a.2 - b.2).abs()
}

#[test]
fn a_lane_leaves_a_layer_that_takes_a_parent_where_it_was() {
    for turn in [0.0, 30.0] {
        let placed = |with_lane: bool| {
            let mut parent = layer(100.0, 40.0, None);
            parent.transform.rotation = Property::fixed(turn);
            let mut child = layer(0.0, 0.0, None);
            let tr = &mut child.transform;
            tr.position_x.animation = Animation::Expression("time * 100.0".into());
            tr.position_y = keyed(&[5.0, 35.0, 65.0], SideInterp::Linear);
            for p in [&mut tr.position_x, &mut tr.position_y] {
                if with_lane {
                    *p = laned(p.clone(), Property::zero());
                }
            }
            let c = comp(vec![parent.clone(), child.clone()]);
            let context = Arc::new(ExpressionContext::detached());
            for (prop, animation) in reparented(&c, &child, Some(parent.id), 1.0, context) {
                child.transform.get_mut(prop).unwrap().animation = animation;
            }
            let tr = &child.transform;
            let rows = [&tr.position_x, &tr.position_y, &tr.rotation];
            [0.0, 0.5, 1.0, 2.0].map(|t| rows.map(|p| p.value_at(t)))
        };
        let (with, without) = (placed(true), placed(false));
        assert!(without[0] != without[3]);
        for (a, b) in with.iter().flatten().zip(without.iter().flatten()) {
            assert!((a - b).abs() < 1e-6, "{turn}: {without:?} became {with:?}");
        }
    }
}

#[test]
fn holds_and_eases_under_lanes_come_through_a_new_parent() {
    let slow = SideInterp::Bezier {
        speed: 0.0,
        influence: 0.8,
    };
    let mut parent = layer(100.0, 40.0, None);
    parent.transform.rotation = Property::fixed(30.0);
    for side in [SideInterp::Hold, slow] {
        let moving = |lane: Option<Property>| {
            let on = |p: Property| match &lane {
                Some(value) => laned(p, value.clone()),
                None => p,
            };
            let mut child = layer(0.0, 0.0, None);
            child.transform.position_x = on(keyed(&[0.0, 100.0, 40.0], side));
            child.transform.position_y = on(keyed(&[0.0, 60.0, -90.0], side));
            carried(&parent, &child).1
        };
        let [before, after] = moving(None);
        for (b, a) in before.iter().zip(&after) {
            assert!(gap(*b, *a) < 0.01, "{side:?}: {before:?} became {after:?}");
        }
        for value in [Property::zero(), Property::fixed(12.0)] {
            let [before, after] = moving(Some(value));
            for (b, a) in before.iter().zip(&after) {
                assert!(gap(*b, *a) < 0.01, "{side:?}: {before:?} became {after:?}");
            }
        }
        let [before, after] = moving(Some(keyed(&[0.0, 30.0, 10.0], side)));
        for (b, a) in before.iter().zip(&after) {
            assert!(gap(*b, *a) < 0.01, "{side:?}: {before:?} became {after:?}");
        }
    }
}

#[test]
fn lanes_come_through_a_new_parent_in_3d() {
    use SideInterp::Linear;
    let mut parent = layer(100.0, 40.0, None);
    parent.switches.three_d = true;
    parent.transform.position_z = Property::fixed(60.0);
    parent.transform.rotation = Property::fixed(35.0);
    let is_laned = |p: &Property| matches!(p.animation, Animation::Layered(_));
    let camera = || LayerKind::Camera {
        zoom: Property::fixed(800.0),
        solve_link: None,
        correction_base: None,
        options: Box::new(CameraOptions::fresh(800.0, (0.0, 0.0, 0.0))),
    };
    let light = || LayerKind::Light {
        light: Default::default(),
    };
    let kinds = [None, Some(camera()), Some(light())];
    for (i, kind) in kinds.into_iter().enumerate() {
        let child = |x: Property, turn: Property| {
            let mut child = layer(0.0, 25.0, None);
            child.switches.three_d = true;
            if let Some(kind) = kind.clone() {
                child.kind = kind;
            }
            child.transform.position_x = x;
            child.transform.orientation[2] = turn;
            carried(&parent, &child)
        };
        let still = || Property::fixed(5.0);
        let turning = || keyed(&[0.0, 80.0, 20.0], Linear);
        let moving = || keyed(&[0.0, 50.0, 10.0], Linear);
        let cases = [
            (still(), turning()),
            (still(), laned(turning(), Property::zero())),
            (still(), laned(still(), moving())),
            (laned(still(), Property::fixed(25.0)), still()),
            (laned(still(), moving()), still()),
            (laned(still(), moving()), turning()),
            (laned(moving(), moving()), laned(turning(), moving())),
        ];
        for (case, (x, turn)) in cases.into_iter().enumerate() {
            let kept = (is_laned(&x), is_laned(&turn));
            let (after, [was, now]) = child(x, turn);
            for (b, a) in was.iter().zip(&now) {
                assert!(gap(*b, *a) < 0.02, "{i}, {case}: {was:?} became {now:?}");
            }
            let tr = &after.transform;
            let is = (is_laned(&tr.position_x), is_laned(&tr.orientation[2]));
            assert_eq!(is, kept, "{i}, {case}");
        }
    }
}

fn turned(position: (f64, f64), turn: f64, scale: f64) -> Layer {
    let mut parent = layer(position.0, position.1, None);
    parent.transform.rotation = Property::fixed(turn);
    parent.transform.scale_x = Property::fixed(scale);
    parent.transform.scale_y = Property::fixed(scale);
    parent
}

fn lanes_of(p: &Property) -> &[Lane] {
    match &p.animation {
        Animation::Layered(stack) => &stack.lanes,
        _ => &[],
    }
}

#[test]
fn a_multiplying_lane_leaves_a_layer_that_takes_a_parent_where_it_was() {
    let half = || lane(Blend::Multiply, Property::fixed(50.0));
    let mut still = layer(0.0, 0.0, None);
    still.transform.position_x = stacked(Property::fixed(100.0), vec![half()]);
    let (after, _) = carried(&turned((30.0, 0.0), 0.0, 100.0), &still);
    let x = &after.transform.position_x;
    assert!((x.value_at(0.0) - 20.0).abs() < 1e-3);
    assert_eq!(lanes_of(x), lanes_of(&still.transform.position_x));

    let moving = || keyed(&[0.0, 80.0, 20.0], SideInterp::Linear);
    let added = || lane(Blend::Additive, Property::fixed(12.0));
    for (turn, scale) in [(0.0, 100.0), (0.0, 50.0), (30.0, 100.0), (30.0, 50.0)] {
        let parent = turned((30.0, 40.0), turn, scale);
        for base in [Property::fixed(64.0), moving()] {
            for lanes in [vec![half()], vec![added(), half(), added()]] {
                let mut child = layer(0.0, 25.0, None);
                let tr = &mut child.transform;
                tr.position_x = stacked(base.clone(), lanes.clone());
                tr.rotation = stacked(base.clone(), lanes.clone());
                tr.scale_x = stacked(Property::fixed(150.0), vec![half()]);
                let (after, [was, now]) = carried_at(1.4, &parent, &child);
                for (b, a) in was.iter().zip(&now) {
                    let gap = gap(*b, *a);
                    assert!(gap < 0.02, "{turn}, {scale}: {was:?} became {now:?}");
                }
                let kept = lanes_of(&after.transform.position_x).len();
                assert_eq!(kept, lanes.len());
            }
        }
    }
}

#[test]
fn a_keyed_multiplying_lane_holds_the_layer_at_its_keys_and_the_playhead() {
    let fading = keyed(&[50.0, 100.0, 20.0], SideInterp::Linear);
    for turn in [0.0, 30.0] {
        let parent = turned((30.0, 40.0), turn, 100.0);
        for base in [
            Property::fixed(64.0),
            keyed(&[10.0, 80.0, 20.0], SideInterp::Linear),
        ] {
            let mut child = layer(0.0, 25.0, None);
            let tr = &mut child.transform;
            let lanes = vec![lane(Blend::Multiply, fading.clone())];
            tr.position_x = stacked(base.clone(), lanes.clone());
            tr.rotation = stacked(base, lanes);
            let (_, [was, now]) = carried_at(1.4, &parent, &child);
            for i in [0, 3, 4, 6, 7] {
                let near = gap(was[i], now[i]) < 0.02;
                assert!(near, "{turn}, {}: {was:?} became {now:?}", MOMENTS[i]);
            }
        }
    }
}

#[test]
fn taking_a_parent_keeps_the_lanes_that_can_be_kept() {
    let over = || lane(Blend::Override, Property::fixed(40.0));
    let nothing = || lane(Blend::Multiply, Property::fixed(0.0));
    let parent = turned((30.0, 40.0), 30.0, 100.0);
    for (lanes, kept) in [
        (vec![off(5.0), over()], 2),
        (
            vec![
                over(),
                off(5.0),
                lane(Blend::Additive, Property::fixed(3.0)),
            ],
            3,
        ),
        (vec![off(5.0), nothing()], 1),
        (vec![nothing()], 0),
    ] {
        let mut child = layer(0.0, 25.0, None);
        child.transform.position_x = stacked(Property::fixed(10.0), lanes);
        let (after, [was, now]) = carried(&parent, &child);
        for (b, a) in was.iter().zip(&now) {
            assert!(gap(*b, *a) < 0.01, "{kept}: {was:?} became {now:?}");
        }
        let lanes = lanes_of(&after.transform.position_x);
        assert_eq!(lanes.len(), kept);
        let off: Vec<_> = lanes.iter().filter(|lane| !lane.enabled).collect();
        assert_eq!(off.len(), usize::from(kept > 0));
    }
}

#[test]
fn a_lane_by_expression_leaves_the_layer_where_it_was_at_the_playhead() {
    let said = |text: &str| Property {
        animation: Animation::Expression(text.into()),
        ..Property::zero()
    };
    let moving = || keyed(&[0.0, 80.0, 20.0], SideInterp::Linear);
    let camera = LayerKind::Camera {
        zoom: Property::fixed(800.0),
        solve_link: None,
        correction_base: None,
        options: Box::new(CameraOptions::fresh(800.0, (0.0, 0.0, 0.0))),
    };
    for kind in [None, Some(camera)] {
        let parent = turned((30.0, 40.0), 30.0, kind.as_ref().map_or(50.0, |_| 100.0));
        for base in [Property::fixed(64.0), moving()] {
            for (blend, text) in [
                (Blend::Additive, "time * 10.0"),
                (Blend::Multiply, "50.0 + time * 10.0"),
            ] {
                let mut child = layer(0.0, 25.0, None);
                if let Some(kind) = &kind {
                    child.kind = kind.clone();
                }
                let lanes = vec![lane(blend, said(text))];
                let tr = &mut child.transform;
                tr.position_x = stacked(base.clone(), lanes.clone());
                tr.rotation = stacked(base.clone(), lanes.clone());
                if kind.is_none() {
                    tr.scale_x = stacked(base.clone(), lanes.clone());
                }
                let (after, [was, now]) = carried_at(1.4, &parent, &child);
                assert!(gap(was[4], now[4]) < 0.02, "{was:?} became {now:?}");
                let x = lanes_of(&after.transform.position_x);
                assert_eq!(x, lanes);
            }
        }
    }
}

fn rectangle(art: &Property) -> LayerKind {
    use lumit_core::shape::{modifier::ShapeEntry, ShapeItem};
    let path = lumit_core::mask::Mask::rectangle(0.0, 0.0, 1.0, 1.0).path;
    let mut item = ShapeItem::filled("Rectangle", path, LinearColour([1.0; 4]));
    item.primitive = serde_json::from_value(serde_json::json!({
        "kind": 0, "position_x": art, "position_y": 0.0, "width": 100.0, "height": 100.0,
    }))
    .unwrap();
    LayerKind::Shape {
        contents: vec![ShapeEntry::Item(item)],
    }
}

#[test]
fn a_shape_whose_art_moves_is_placed_and_followed_where_it_is_drawn() {
    let said = Property {
        animation: Animation::Expression("time * 60.0".into()),
        ..Property::zero()
    };
    let t = 1.4;
    let at = |c: &Composition, i: usize| {
        let mut doc = Document::new();
        doc.items.push(ProjectItem::Composition(c.clone().into()));
        let context = comp_context(&Arc::new(doc), c, t);
        world_placement(c, &c.layers[i], t, context)
    };
    for art in [keyed(&[0.0, 60.0, 120.0], SideInterp::Linear), said] {
        let mut parent = layer(100.0, 40.0, None);
        parent.kind = rectangle(&art);
        let child = layer(5.0, 60.0, None);
        let mut c = comp(vec![parent.clone(), child.clone()]);
        let drawn = at(&c, 0);
        assert!((drawn[3][0] - 184.0).abs() < 1e-3, "{drawn:?}");

        let was = at(&c, 1);
        let mut doc = Document::new();
        doc.items.push(ProjectItem::Composition(c.clone().into()));
        c.layers[1].parent = Some(parent.id);
        for op in super::attach::parent_ops(&Arc::new(doc), c.id, child.id, Some(parent.id), t) {
            if let lumit_core::ops::Op::SetTransformProperty {
                prop, animation, ..
            } = op
            {
                c.layers[1].transform.get_mut(prop).unwrap().animation = animation;
            }
        }
        let now = at(&c, 1);
        for (b, a) in was.iter().flatten().zip(now.iter().flatten()) {
            assert!((b - a).abs() < 1e-3, "{was:?} became {now:?}");
        }
    }
}
