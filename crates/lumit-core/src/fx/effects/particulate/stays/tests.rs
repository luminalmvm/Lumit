use bytemuck::Zeroable;
use uuid::Uuid;

use super::*;
use crate::anim::{Animation, Keyframe, Property, SideInterp};
use crate::edits::{new_comp_ops, CompSettings};
use crate::fx::effects::particulate::systems::set_bool;
use crate::fx::phys::emit_plan::Pose;
use crate::ops::{apply, Op};
use crate::scene_layer::SceneLayer;
use crate::time::Rational;

const PPM: f64 = 100.0;

fn slide(from: f64, to: f64) -> Property {
    let key = |at: i64, value: f64| Keyframe {
        time: Rational::new(at, 1).unwrap(),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    Property {
        animation: Animation::Keyframed(vec![key(0, from), key(1, to)]),
        extra: Default::default(),
    }
}

fn placed(change: impl FnOnce(&mut Layer)) -> (Arc<Document>, Uuid) {
    let mut doc = Document::new();
    let (comp, ops) = new_comp_ops(&doc, CompSettings::default(), None);
    for op in &ops {
        apply(&mut doc, op).unwrap();
    }
    let mut layer = SceneLayer::Particles
        .make(doc.comp(comp).unwrap(), "Particles".into())
        .unwrap();
    change(&mut layer);
    let layer = Box::new(layer);
    let add = Op::AddLayer {
        comp,
        index: 0,
        layer,
    };
    apply(&mut doc, &add).unwrap();
    (Arc::new(doc), comp)
}

fn carried(doc: &Arc<Document>, comp: Uuid, times: [f64; 2]) -> Settings {
    let comp = doc.comp(comp).unwrap();
    let layer = &comp.layers[0];
    let mut s = Settings::zeroed();
    s.origin = [1.0, 2.0, 3.0];
    s.force_slots[0].what = 1;
    s.force_slots[0].at = [1.0, 0.0, 0.0];
    s.force_slots[0].towards = [0.0, 2.0, 0.0];
    carry((doc, comp, layer, &layer.effects[0]), times, PPM, &mut s);
    s.carried_over(times[0], times[1] - times[0]);
    s
}

fn near(a: [f32; 3], b: [f32; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4)
}

fn right_and_down(l: &mut Layer) {
    l.transform.position_x = slide(0.0, 200.0);
    l.transform.position_y = slide(0.0, 100.0);
}

#[test]
fn births_follow_a_moving_layer_part_way_through_a_frame() {
    let (doc, comp) = placed(right_and_down);
    let s = carried(&doc, comp, [0.0, 1.0]);
    assert_eq!(s.carried, 1);
    let pose = Pose {
        pos: [0.0; 3],
        dir: [0.0, 1.0, 0.0],
        axis: [1.0, 0.0, 0.0],
        end: [0.0, 0.0, 1.0],
    };
    for (t, x, y) in [(0.0, 0.0, 0.0), (0.5, 1.0, -0.5), (1.0, 2.0, -1.0)] {
        let p = s.carried_pose(t, pose);
        assert!(near(p.pos, [x, y, 0.0]), "{t}: {:?}", p.pos);
        assert!(near(p.end, [x, y, 1.0]), "{t}: {:?}", p.end);
        assert!(near(p.dir, pose.dir) && near(p.axis, pose.axis));
    }
}

#[test]
fn a_later_frame_starts_from_where_the_layer_is_by_then() {
    let (doc, comp) = placed(right_and_down);
    let s = carried(&doc, comp, [0.5, 1.0]);
    assert!(near(s.emitter(), [2.0, 1.5, 3.0]), "{:?}", s.emitter());
    assert!(near(s.force_slots[0].at, [2.0, -0.5, 0.0]));
    assert!(near(s.force_slots[0].towards, [0.0, 1.0, 0.0]));
    let line = s.carried_line(&[[0.0, 0.0, 0.0, 4.0]]).unwrap();
    assert!((line[0][3] - 4.0).abs() < 1e-4);
    assert!(near([line[0][0], line[0][1], line[0][2]], [1.0, -0.5, 0.0]));
}

#[test]
fn a_layer_that_grows_carries_its_path_at_the_new_size() {
    let (doc, comp) = placed(|l| {
        l.transform.scale_x = slide(100.0, 300.0);
        l.transform.scale_y = slide(100.0, 300.0);
        l.transform.scale_z = slide(100.0, 300.0);
    });
    let s = carried(&doc, comp, [0.5, 1.0]);
    let line = s.carried_line(&[[0.0, 0.0, 0.0, 4.0]]).unwrap();
    assert!((line[0][3] - 8.0).abs() < 1e-3, "{:?}", line[0]);
    assert!(near(s.force_slots[0].towards, [0.0, 1.0, 0.0]));
}

#[test]
fn nothing_is_carried_without_a_move_or_with_the_row_off() {
    let off = |l: &mut Layer| {
        right_and_down(l);
        set_bool(&mut l.effects[0], STAY_BEHIND, false);
    };
    let flat = |l: &mut Layer| {
        right_and_down(l);
        l.switches.three_d = false;
    };
    for (doc, comp) in [placed(|_| ()), placed(off), placed(flat)] {
        let s = carried(&doc, comp, [0.0, 1.0]);
        assert_eq!(s.carried, 0);
        assert_eq!(s.emitter(), s.origin);
        assert_eq!(s.force_slots[0].towards, [0.0, 2.0, 0.0]);
        assert!(s.carried_line(&[[0.0; 4]]).is_none());
        let pose = Pose {
            pos: [5.0; 3],
            dir: [0.0, 2.0, 0.0],
            axis: [1.0, 0.0, 0.0],
            end: [6.0; 3],
        };
        assert_eq!(s.carried_pose(1.0, pose).pos, pose.pos);
    }
}

#[test]
fn a_layer_stays_only_when_every_particulate_on_it_does() {
    let (doc, comp) = placed(|_| ());
    let mut layer = doc.comp(comp).unwrap().layers[0].clone();
    assert!(layer_stays(&layer));
    let mut second = layer.effects[0].clone();
    set_bool(&mut second, STAY_BEHIND, false);
    layer.effects.push(second);
    assert!(!layer_stays(&layer));
    layer.effects.clear();
    assert!(!layer_stays(&layer));
}

#[test]
fn an_expression_on_the_layer_or_its_parent_is_noticed() {
    let (doc, id) = placed(|_| ());
    let mut comp = doc.comp(id).unwrap().clone();
    let child = comp.layers[0].clone();
    assert!(!expressed(&comp, &child));
    let mut parent = child.clone();
    parent.id = Uuid::now_v7();
    parent.transform.rotation.animation = Animation::Expression("time * 90".into());
    assert!(expressed(&comp, &parent));
    comp.layers[0].parent = Some(parent.id);
    comp.layers.push(parent);
    let child = comp.layers[0].clone();
    assert!(expressed(&comp, &child));
}
