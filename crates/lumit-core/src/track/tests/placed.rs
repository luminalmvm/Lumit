use super::*;
use crate::stabilise::motion::apply as carry;
use crate::stabilise::place::layer_to_comp;

fn placed(l: &mut Layer, at: (f64, f64), scale: f64, turn: f64) {
    l.transform.position_x = Property::fixed(at.0);
    l.transform.position_y = Property::fixed(at.1);
    l.transform.scale_x = Property::fixed(scale);
    l.transform.scale_y = Property::fixed(scale);
    l.transform.rotation = Property::fixed(turn);
}

fn on_comp(doc: &Document, comp: Uuid, layer: Uuid, t: f64, p: [f64; 2]) -> [f64; 2] {
    let doc = Arc::new(doc.clone());
    let c = doc.comp(comp).unwrap();
    let l = layer_of(&doc, comp, layer);
    carry(&layer_to_comp(&doc, c, l, t).unwrap(), p).unwrap()
}

fn near(got: [f64; 2], want: [f64; 2], what: &str) {
    assert!(
        (got[0] - want[0]).hypot(got[1] - want[1]) < 1e-6,
        "{what}: wanted {want:?}, got {got:?}"
    );
}

/// Large footage fitted into the comp, and a pinned layer that is itself moved
/// and scaled: the pin's corners still land on the surface as the comp shows it.
#[test]
fn a_corner_pin_lands_on_the_surface_wherever_both_layers_sit() {
    let media = Uuid::now_v7();
    let mut shot = planar(layer("shot", LayerKind::Footage { item: media }, 2));
    placed(&mut shot, (40.0, 25.0), 50.0, 10.0);
    let effect = shot.effects[0].id;
    let mut target = layer("screen", LayerKind::Null, 2);
    placed(&mut target, (300.0, 120.0), 80.0, -20.0);
    let (tracked_id, target_id) = (shot.id, target.id);
    let c = comp("main", vec![target, shot]);
    let comp_id = c.id;
    let mut doc = document(vec![c]);
    let store = SyntheticPlane { track: effect };

    let op = corner_pin_from_track(&doc, comp_id, tracked_id, effect, target_id, &store).unwrap();
    apply(&mut doc, &op).unwrap();
    let effects = layer_of(&doc, comp_id, target_id).effects.clone();
    for n in [0i64, 29, 59] {
        let t = n as f64 / 30.0;
        for (i, (x, y)) in CORNER_PIN_POINTS.into_iter().enumerate() {
            let pin = [pin_value(&effects, x, t), pin_value(&effects, y, t)];
            near(
                on_comp(&doc, comp_id, target_id, t, pin),
                on_comp(&doc, comp_id, tracked_id, t, SyntheticPlane::quad(n)[i]),
                &format!("corner {i} at frame {n}"),
            );
        }
    }
}

/// A layer put on the surface's centre stays on it, with the shot scaled and
/// moving and the layer hung from a turned parent.
#[test]
fn transform_keys_stay_on_the_surface_wherever_both_layers_sit() {
    let media = Uuid::now_v7();
    let mut shot = planar(layer("shot", LayerKind::Footage { item: media }, 2));
    placed(&mut shot, (40.0, 25.0), 50.0, 0.0);
    shot.transform.position_x = retime(&[(0, 40.0), (59, 200.0)]);
    let effect = shot.effects[0].id;
    let mut parent = layer("parent", LayerKind::Null, 2);
    placed(&mut parent, (500.0, 300.0), 200.0, 30.0);
    let mut target = layer("logo", LayerKind::Null, 2);
    target.parent = Some(parent.id);
    let (tracked_id, parent_id, target_id) = (shot.id, parent.id, target.id);
    let c = comp("main", vec![target, parent, shot]);
    let comp_id = c.id;
    let mut doc = document(vec![c]);

    let start = on_comp(&doc, comp_id, tracked_id, 0.0, MovingPlane::centre(0));
    let into = {
        let held = Arc::new(doc.clone());
        let c = held.comp(comp_id).unwrap();
        let m = layer_to_comp(&held, c, layer_of(&held, comp_id, parent_id), 0.0).unwrap();
        crate::stabilise::motion::invert(&m).unwrap()
    };
    let at = carry(&into, start).unwrap();
    for (prop, value) in [
        (TransformProp::PositionX, at[0]),
        (TransformProp::PositionY, at[1]),
    ] {
        apply(
            &mut doc,
            &Op::SetTransformProperty {
                comp: comp_id,
                layer: target_id,
                prop,
                animation: Animation::Static(value),
            },
        )
        .unwrap();
    }

    let store = MovingPlane { track: effect };
    let op =
        transform_from_track(&doc, comp_id, tracked_id, effect, target_id, true, &store).unwrap();
    apply(&mut doc, &op).unwrap();
    for n in [0i64, 20, 59] {
        let t = n as f64 / 30.0;
        near(
            on_comp(&doc, comp_id, target_id, t, [0.0, 0.0]),
            on_comp(&doc, comp_id, tracked_id, t, MovingPlane::centre(n)),
            &format!("frame {n}"),
        );
        let turned = tr_value(&doc, comp_id, target_id, TransformProp::Rotation, t);
        assert!((turned - MovingPlane::degrees(n)).abs() < 1e-6, "{turned}");
    }
}
