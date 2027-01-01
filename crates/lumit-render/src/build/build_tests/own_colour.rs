use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
use lumit_core::model::{ProjectItem, SolidDef};
use lumit_core::sequence::placement::as_sequence;

use super::*;

#[test]
fn a_solid_in_changing_colours_draws_them_whole_and_cut() {
    let solid = SolidDef {
        id: Uuid::now_v7(),
        name: "Card".into(),
        colour: LinearColour([0.0, 0.0, 0.0, 1.0]),
        width: 64,
        height: 64,
        extra: serde_json::Map::new(),
    };
    let mut layer = base_layer(
        "Card".into(),
        LayerKind::Solid { def: solid.id },
        Rational::new(10, 1).unwrap(),
        TransformGroup::default(),
    );
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Solid(solid));
    let doc = std::sync::Arc::new(doc);
    let map: HashMap<Uuid, &CompLayerPixels> = HashMap::new();
    let still = |layer: &Layer, t: f64| {
        crate::build::fx_key::still_input_key(&doc, layer, &map, t, (8, 8), &Default::default())
            .unwrap()
    };
    assert_eq!(still(&layer, 0.0), still(&layer, 1.0));

    let key = |at: i64, value: f64| Keyframe {
        time: Rational::new(at, 1).unwrap(),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    layer.transform.own_colour[0] = Property {
        animation: Animation::Keyframed(vec![key(0, 0.0), key(1, 1.0)]),
        ..Property::zero()
    };
    assert_ne!(still(&layer, 0.0), still(&layer, 1.0));

    let cut = as_sequence(&layer).unwrap().unwrap();
    let red = |layer: &Layer, t: f64| {
        let comp = comp_with(60, vec![layer.clone()]);
        let draws = build_comp_draws(&doc, &comp, t, &map, &mut vec![comp.id]);
        match &draws[0].source {
            DrawSource::Pixels { rgba, .. } => rgba[0],
            _ => panic!("a solid draws pixels"),
        }
    };
    for layer in [&layer, &cut] {
        assert_eq!((red(layer, 0.0), red(layer, 1.0)), (0, 255));
    }
}
