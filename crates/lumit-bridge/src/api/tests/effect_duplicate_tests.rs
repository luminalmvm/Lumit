//! Duplicating effects in place.

use super::*;

/// The copy sits right after its original with the same keys and a name of
/// its own, and one undo takes it away again.
#[test]
fn a_duplicated_effect_follows_its_original_with_its_keys() {
    let (project, layer) = project_with_layer();
    layer.add_effect("blur".into()).expect("blur");
    layer.add_effect("glow".into()).expect("glow");
    let key = |num: i64, value: f64| BridgeKeyframe {
        time: BridgeRational { num, den: 1 },
        value,
        interp_in: BridgeSideInterp::Linear,
        interp_out: BridgeSideInterp::Linear,
    };
    let mut staged = layer.get_effects().expect("effects");
    staged[0]
        .set_value(
            "radius".into(),
            BridgeEffectValue::Float(BridgeScalar::Keyframed(vec![key(1, 0.0), key(2, 40.0)])),
        )
        .expect("animated");
    layer.set_effects(staged, None, None).expect("committed");
    let before = layer.get_effects().expect("effects");

    let made = layer
        .duplicate_effects(vec![before[0].id()])
        .expect("duplicated");

    let after = layer.get_effects().expect("effects");
    let ids: Vec<Uuid> = after.iter().map(|e| e.id()).collect();
    assert_eq!(ids, vec![before[0].id(), made[0], before[1].id()]);
    assert_eq!(
        after[1].get_value("radius".into()).expect("radius"),
        before[0].get_value("radius".into()).expect("radius"),
        "the copy keeps its keys where they were"
    );
    assert_eq!(
        after[1].get_info().custom_name.as_deref(),
        Some("Gaussian blur 2"),
        "the copy has a name of its own, so a link or an expression reaches it"
    );

    project.undo().expect("undone");
    assert_eq!(layer.get_effects().expect("effects").len(), 2);
}

#[test]
fn a_duplicated_effect_keeps_the_points_on_its_wire() {
    let (_project, layer) = project_with_layer();
    let (blur, _) = wiggle_into_blur(&layer);
    let wire = format!("e:{blur}/radius");
    layer
        .set_graph_ties(vec![crate::api::wire_tie::BridgeWireTie {
            x: 10.0,
            y: 20.0,
            wires: vec![wire],
            point: true,
        }])
        .expect("a point");
    let made = layer.duplicate_effects(vec![blur]).expect("duplicated");
    let ties = layer.get_graph_ties().expect("ties");
    assert_eq!(ties.len(), 2);
    assert!(ties[1].wires[0].contains(&made[0].to_string()));
}
