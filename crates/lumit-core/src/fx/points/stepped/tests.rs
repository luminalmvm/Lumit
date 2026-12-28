#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::expression::ExpressionContext;
use std::sync::Arc;

#[test]
fn a_collider_turned_in_3d_is_a_surface() {
    use super::collider::Collider;
    use crate::anim::Property;
    use crate::model::*;
    use crate::time::{Duration, FrameRate, Rational};

    let solid = SolidDef {
        id: uuid::Uuid::now_v7(),
        name: "Solid".into(),
        colour: LinearColour::BLACK,
        width: 1920,
        height: 1080,
        extra: serde_json::Map::new(),
    };
    let item = ProjectItem::Solid(solid.clone());
    let mut comp = Composition {
        graph: None,
        master_volume_db: 0.0,
        master_keys: None,
        master_automation: Default::default(),
        loudness_target: None,
        lighting: Default::default(),
        blending: Default::default(),
        sound_mix: false,
        groups: Vec::new(),
        beat_grid: None,
        id: uuid::Uuid::now_v7(),
        name: "Scene".into(),
        width: 1920,
        height: 1080,
        frame_rate: FrameRate::new(30, 1).unwrap(),
        duration: Duration(Rational::new(5, 1).unwrap()),
        background: LinearColour::BLACK,
        work_area: None,
        layers: Vec::new(),
        markers: Vec::new(),
        motion_blur: MotionBlur::default(),
        extra: serde_json::Map::new(),
    };
    let layer = |comp: &Composition| {
        let mut l = crate::comp_graph::read_layer(uuid::Uuid::now_v7(), &item, comp).unwrap();
        l.switches.three_d = true;
        l
    };
    let mut owner = layer(&comp);
    owner.switches.three_d = false;
    let facing = layer(&comp);
    let mut floor = layer(&comp);
    floor.transform.rotation_x = Property::fixed(-90.0);
    floor.transform.position_y = Property::fixed(800.0);
    comp.layers = vec![owner.clone(), facing.clone(), floor.clone()];
    let mut doc = Document::new();
    doc.items.push(item.clone());
    doc.items
        .push(ProjectItem::Composition(comp.clone().into()));
    let context = ExpressionContext {
        document: Arc::new(doc.clone()),
        comp: Some(comp.id),
        layer: Some(owner.id),
        comp_time: 0.0,
        current_depth: 0,
        inputs: None,
    };
    let walls = Collider::of_in_3d(&doc, &comp, &owner, &facing, 0.0, &context);
    let surface = Collider::of_in_3d(&doc, &comp, &owner, &floor, 0.0, &context);
    assert!(!walls.is_surface());
    assert!(surface.is_surface());

    let mut moving = facing.clone();
    moving.transform.position_x = Property {
        animation: crate::anim::Animation::Expression("time * 100.0".into()),
        ..Property::zero()
    };
    let mut slow = comp.clone();
    let half = [(0, 0.0), (4, 2.0)].map(|(at, value)| crate::anim::Keyframe {
        time: Rational::new(at, 1).unwrap(),
        value,
        interp_in: crate::anim::SideInterp::Linear,
        interp_out: crate::anim::SideInterp::Linear,
    });
    slow.groups = vec![crate::group::LayerGroup {
        id: uuid::Uuid::now_v7(),
        name: "Slow".into(),
        label: 0,
        position: None,
        pass_through: false,
        retime: Some(Property {
            animation: crate::anim::Animation::Keyframed(half.to_vec()),
            ..Property::zero()
        }),
        members: vec![moving.id],
        effects: Vec::new(),
    }];
    let edges = |comp: &Composition, t: f64| {
        let hit = Collider::of_in_3d(&doc, comp, &owner, &moving, t, &context);
        hit.edges().to_vec()
    };
    assert_ne!(edges(&comp, 1.0), edges(&comp, 2.0));
    assert_eq!(edges(&slow, 2.0), edges(&comp, 1.0), "at its group's pace");
}
