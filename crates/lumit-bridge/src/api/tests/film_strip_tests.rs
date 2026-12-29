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

#[test]
fn a_new_path_is_one_step_and_only_a_picture_layer_is_offered_one() {
    use crate::api::film_path::BridgeNewPath;
    let (project, layer) = project_with_layer();
    let rows = |layer: &LayerReference| layer.get_effects().expect("the stack")[0].get_info();
    layer.add_effect("film_strip".into()).expect("a strip");
    let hidden = rows(&layer).hidden_rows;
    assert!(hidden.contains(&"follow".into()) && !hidden.contains(&"view".into()));

    let comp = CompositionReference::new(layer.project_id, layer.comp_id);
    let layer = comp.add_solid_layer(None).expect("a solid");
    layer.add_effect("film_strip".into()).expect("a strip");
    let info = rows(&layer);
    assert_eq!(info.hidden_rows, ["width"]);
    let before = layer.item().expect("the layer");
    layer
        .lay_film(info.id, BridgeNewPath::Coil)
        .expect("a coil laid");
    assert_eq!(rows(&layer).hidden_rows, ["view"]);
    let path = layer.motion_path().expect("read").expect("a path");
    assert_eq!(path.keys.len(), 13);
    assert_eq!(path.depths.len(), path.samples.len() / 2);
    project.undo().expect("undone");
    let after = layer.item().expect("the layer");
    assert_eq!(after.transform, before.transform);
    assert_eq!(after.effects, before.effects);
    assert!(!after.switches.three_d);

    let points = vec![100.0, 100.0, 0.0, 900.0, 300.0, 200.0, 1500.0, 200.0, -50.0];
    layer.lay_drawn_film(info.id, points).expect("drawn");
    let path = layer.motion_path().expect("read").expect("a path");
    let at = path.keys.iter().map(|k| [k.x, k.y, k.z]);
    assert_eq!(at.last(), Some([1500.0, 200.0, -50.0]));
    assert!(layer.lay_drawn_film(info.id, vec![f64::NAN; 6]).is_err());

    let still = layer.item().expect("the layer").transform;
    let anchor = [&still.anchor_x, &still.anchor_y].map(|a| a.value_at(0.0));
    let met = |x: f64, y: f64| {
        let from = vec![x - 100.0 + anchor[0], y - 100.0 + anchor[1], -5000.0];
        layer.get_model_hit(from, vec![0.0, 0.0, 1.0], 0)
    };
    let on = met(900.0, 300.0).expect("asked").expect("on the film");
    assert!((on - 5200.0).abs() < 60.0, "{on}");
    assert_eq!(met(900.0, 900.0).expect("asked"), None);
    let corners = layer.get_model_box(0).expect("a box");
    let across: Vec<f64> = corners
        .chunks(3)
        .map(|p| p[0] - anchor[0] + 100.0)
        .collect();
    let ends = |v: &[f64]| {
        v.iter()
            .fold((f64::MAX, f64::MIN), |e, x| (e.0.min(*x), e.1.max(*x)))
    };
    let (from, to) = ends(&across);
    assert!(
        (from - 100.0).abs() < 40.0 && (to - 1500.0).abs() < 40.0,
        "{from} {to}"
    );
}
