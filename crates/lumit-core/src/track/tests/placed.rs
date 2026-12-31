use super::*;
use crate::sequence::geometry::{PicturePlacement, Sizing};
use crate::sequence::Clip;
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

struct Worn {
    row: Layer,
    effect: Uuid,
    source: fn(i64) -> i64,
}

const FROM: i64 = 33;
const LENGTH: i64 = 30;

fn moved(p: [f64; 2], at: [f64; 2], by: f64, degrees: f64) -> [f64; 2] {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let (x, y) = (p[0] * by, p[1] * by);
    [at[0] + x * cos - y * sin, at[1] + x * sin + y * cos]
}

impl Worn {
    fn all() -> Vec<Self> {
        vec![
            Self::new(None, |n| 10 + n),
            Self::new(Some(retime(&[(0, 0.0), (30, 59.0 / 30.0)])), |n| {
                (n as f64 * 59.0 / 30.0).round() as i64
            }),
            Self::new(Some(retime(&[(0, 50.0 / 30.0), (30, 20.0 / 30.0)])), |n| {
                50 - n
            }),
        ]
    }

    fn new(speed: Option<Property>, source: fn(i64) -> i64) -> Self {
        let media = ClipSource::Footage(Uuid::now_v7());
        let before = Clip::new(media, rat(0, 1), rat(1, 1), rat(0, 1), rat(1, 1));
        let mut clip = Clip::new(media, rat(10, 30), rat(40, 30), rat(1, 1), rat(1, 1));
        let after = Clip::new(media, rat(0, 1), rat(1, 1), rat(2, 1), rat(1, 1));
        let track = crate::fx::builtins::instantiate(PLANAR_TRACK).unwrap();
        let effect = track.id;
        clip.effects.push(track);
        clip.retime = speed;
        let mut own = PicturePlacement::new((960.0, 540.0), (1920.0, 1080.0), Sizing::Fit);
        own.transform.position_x = retime(&[(0, 700.0), (30, 730.0)]);
        own.transform.position_y = Property::fixed(300.0);
        own.transform.scale_x = Property::fixed(40.0);
        own.transform.scale_y = Property::fixed(40.0);
        own.transform.rotation = Property::fixed(25.0);
        clip.placement = Some(Box::new(own));
        let clips = vec![before, clip, after].into();
        let mut row = layer("row", LayerKind::Sequence { clips }, 4);
        row.start_offset = CompTime(rat(3, 30));
        placed(&mut row, (40.0, 25.0), 50.0, 10.0);
        row.transform.position_x = retime(&[(0, 40.0), (90, 130.0)]);
        Self {
            row,
            effect,
            source,
        }
    }

    fn on_comp(&self, own: i64, p: [f64; 2]) -> [f64; 2] {
        let in_clip = (own - FROM) as f64;
        let p = [p[0] - 480.0, p[1] - 270.0];
        let in_row = moved(p, [700.0 + in_clip, 300.0], 0.8, 25.0);
        moved(in_row, [40.0 + (own - 3) as f64, 25.0], 0.5, 10.0)
    }

    fn frame(&self, own: i64) -> i64 {
        (self.source)(own - FROM)
    }
}

#[test]
fn keys_from_a_clips_own_track_land_on_the_clip_at_its_speed() {
    for (case, worn) in Worn::all().into_iter().enumerate() {
        for slow in [1, 2] {
            let mut target = layer("screen", LayerKind::Null, 4);
            placed(&mut target, (300.0, 120.0), 80.0, -20.0);
            let (row, target_id) = (worn.row.id, target.id);
            let mut c = comp("main", vec![target, worn.row.clone()]);
            if slow == 2 {
                c.groups = vec![slowed(&[row])];
            }
            let id = c.id;
            let mut doc = document(vec![c]);
            let store = SyntheticPlane { track: worn.effect };
            let op = corner_pin_from_track(&doc, id, row, worn.effect, target_id, &store).unwrap();
            apply(&mut doc, &op).unwrap();
            let effects = layer_of(&doc, id, target_id).effects.clone();
            let mut params = effects.last().unwrap().params.iter();
            let first = params.find(|p| p.id == CORNER_PIN_POINTS[0].0).unwrap();
            let crate::model::EffectValue::Float(first) = &first.value else {
                panic!("a number");
            };
            let Animation::Keyframed(keys) = &first.animation else {
                panic!("keys");
            };
            let (from, to) = (FROM * slow, ((FROM + LENGTH) * slow).min(120));
            assert_eq!(keys.len() as i64, to - from, "only over the clip");
            assert_eq!(keys[0].time, rat(from, 30));
            for own in [FROM, FROM + 9, FROM + 20, FROM + 26] {
                let t = (own * slow) as f64 / 30.0;
                for (i, (x, y)) in CORNER_PIN_POINTS.into_iter().enumerate() {
                    let pin = [pin_value(&effects, x, t), pin_value(&effects, y, t)];
                    near(
                        on_comp(&doc, id, target_id, t, pin),
                        worn.on_comp(own, SyntheticPlane::quad(worn.frame(own))[i]),
                        &format!("case {case}, {slow} times slower, corner {i} at {own}"),
                    );
                }
            }
        }
    }
}

#[test]
fn transform_keys_from_a_clips_own_track_follow_the_clip() {
    for (case, worn) in Worn::all().into_iter().enumerate() {
        let target = layer("logo", LayerKind::Null, 4);
        let (row, target_id) = (worn.row.id, target.id);
        let c = comp("main", vec![target, worn.row.clone()]);
        let id = c.id;
        let mut doc = document(vec![c]);
        let store = MovingPlane { track: worn.effect };
        let op = transform_from_track(&doc, id, row, worn.effect, target_id, true, &store).unwrap();
        apply(&mut doc, &op).unwrap();
        let read = |prop, own: i64| tr_value(&doc, id, target_id, prop, own as f64 / 30.0);
        let place = |own| {
            [
                read(TransformProp::PositionX, own),
                read(TransformProp::PositionY, own),
            ]
        };
        let shown = |own| worn.on_comp(own, MovingPlane::centre(worn.frame(own)));
        let turn = |own| MovingPlane::degrees(worn.frame(own));
        let (first, at, start) = (FROM, place(FROM), shown(FROM));
        for own in [FROM + 9, FROM + 20, FROM + 29] {
            let (went, goes) = (place(own), shown(own));
            near(
                [went[0] - at[0], went[1] - at[1]],
                [goes[0] - start[0], goes[1] - start[1]],
                &format!("case {case} at {own}"),
            );
            let turned = read(TransformProp::Rotation, own) - read(TransformProp::Rotation, first);
            let wanted = turn(own) - turn(first);
            assert!((turned - wanted).abs() < 1e-6, "{turned} for {wanted}");
        }
    }
}
