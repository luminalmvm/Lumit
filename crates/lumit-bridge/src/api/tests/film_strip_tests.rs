use super::*;
use crate::api::grade_groups::{BridgeGradePart, BridgeShotId};

#[test]
fn a_strip_on_a_group_header_or_in_a_shared_grade_keeps_its_holes_in_frame() {
    let (project, layer) = project_with_layer();
    let comp = CompositionReference::new(layer.project_id, layer.comp_id);
    let header = comp
        .group_layers(vec![layer.layer_id], "Unit".into())
        .expect("a group");
    comp.set_group_pass_through(header, false)
        .expect("a picture of its own");
    comp.add_group_effect(header, "film_strip".into())
        .expect("a strip on the header");
    let shot = BridgeShotId {
        comp: layer.comp_id,
        layer: layer.layer_id,
        clip: None,
    };
    let grade = project.create_grade_group(vec![shot]).expect("a grade");
    layer
        .add_grade_group_effect(grade, BridgeGradePart::Pre, "film_strip".into())
        .expect("a strip in the grade");

    let on_header = || comp.get_group_effects(header).expect("the header's");
    let in_grade = || {
        let list = layer.get_grade_group_effects(grade, BridgeGradePart::Pre);
        list.expect("the grade's")
    };
    let homes: [&dyn Fn() -> Vec<BridgeEffectInstance>; 2] = [&on_header, &in_grade];
    for strips in homes {
        for (row, value, view) in [
            (
                "view",
                BridgeEffectValue::Float(BridgeScalar::Static(1.0)),
                1.0,
            ),
            ("direction", BridgeEffectValue::Choice(1), 1.95),
        ] {
            let mut staged = strips();
            staged[0].set_value(row.into(), value).expect("set");
            layer.set_effects(staged, None, None).expect("committed");
            let now = strips()[0].get_effects().float_at("view", 0.0);
            let now = now.expect("Frames in view");
            assert!((now - view).abs() < 1e-6, "{row} {now}");
        }
    }
}
