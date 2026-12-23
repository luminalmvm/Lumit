use super::*;
use crate::api::layer::{BridgeMask, BridgeMaskMode, BridgeVertex};
use lumit_core::time::Rational;

fn square(x: f64) -> Vec<BridgeVertex> {
    [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)]
        .map(|(cx, cy)| BridgeVertex {
            x: cx + x,
            y: cy,
            tan_in_x: 0.0,
            tan_in_y: 0.0,
            tan_out_x: 0.0,
            tan_out_y: 0.0,
        })
        .to_vec()
}

fn mask(name: &str) -> BridgeMask {
    BridgeMask {
        id: Uuid::now_v7(),
        name: name.into(),
        vertices: square(0.0),
        closed: true,
        inverted: false,
        opacity: BridgeScalar::Static(100.0),
        mode: BridgeMaskMode::Add,
        feather: BridgeScalar::Static(0.0),
        vertex_feather: Vec::new(),
        expansion: BridgeScalar::Static(0.0),
        colour: None,
        path_keys: Vec::new(),
    }
}

fn mask_key(layer: &LayerReference, id: Uuid, at: Rational) -> lumit_core::mask::BezierPath {
    let item = layer.item().expect("the layer");
    let mask = item.masks.iter().find(|m| m.id == id).expect("the mask");
    let key = mask.path_keys.iter().find(|k| k.time == at).expect("a key");
    key.path.clone()
}

const ZERO: BridgeRational = BridgeRational { num: 0, den: 1 };
const ONE: BridgeRational = BridgeRational { num: 1, den: 1 };

/// A pasted mask path is the shape as it was at the copy: an edit to the
/// source in between does not reach the paste.
#[test]
fn a_pasted_mask_path_is_the_shape_that_was_copied() {
    let (_project, layer) = project_with_layer();
    let (from, onto) = (mask("From"), mask("Onto"));
    layer.add_mask(from.clone()).expect("added");
    layer.add_mask(onto.clone()).expect("added");
    layer.toggle_mask_path_key(from.id, ZERO).expect("keyed");
    let copied_shape = mask_key(&layer, from.id, Rational::ZERO);

    let copied = layer.copy_path_keys(from.id, vec![ZERO]).expect("copied");
    layer
        .set_mask(
            BridgeMask {
                vertices: square(25.0),
                ..from.clone()
            },
            Some(ZERO),
        )
        .expect("the source edited after the copy");
    assert_ne!(mask_key(&layer, from.id, Rational::ZERO), copied_shape);

    assert!(layer
        .paste_path_keys(onto.id, copied, vec![ZERO], vec![ONE])
        .expect("pasted"));
    let one = Rational::new(1, 1).expect("1 s");
    assert_eq!(mask_key(&layer, onto.id, one), copied_shape);
}

#[test]
fn a_path_pasted_between_a_mask_and_a_shape_stays_on_the_art() {
    let (project, layer) = project_with_layer();
    let comp = CompositionReference::new(project.id, layer.comp_id());
    let shape = comp
        .add_shape_layer("Art".into(), vec![shape_item("Square", 20.0, 30.0, 10.0)])
        .expect("a shape layer");
    let id = shape_items(&shape.get_shape_contents().expect("contents"))[0].id;
    let over = mask("Over");
    shape.add_mask(over.clone()).expect("added");
    shape.toggle_mask_path_key(over.id, ZERO).expect("keyed");

    let copied = shape.copy_path_keys(over.id, vec![ZERO]).expect("copied");
    assert!(shape
        .paste_path_keys(id, copied, vec![ZERO], vec![ONE])
        .expect("pasted onto the shape"));
    let item = shape.item().expect("the layer");
    let lumit_core::model::LayerKind::Shape { contents } = &item.kind else {
        panic!("a shape layer");
    };
    let art = lumit_core::shape::modifier::items(contents)[0];
    assert_eq!(art.path_keys[0].path, art.path);

    let back = shape.copy_path_keys(id, vec![ONE]).expect("copied");
    assert!(shape
        .paste_path_keys(over.id, back, vec![ONE], vec![ONE])
        .expect("pasted back onto the mask"));
    let one = Rational::new(1, 1).expect("1 s");
    assert_eq!(
        mask_key(&shape, over.id, one),
        mask_key(&shape, over.id, Rational::ZERO)
    );

    let moving = comp
        .add_shape_layer(
            "Moving".into(),
            vec![shape_item("Square", 20.0, 30.0, 10.0)],
        )
        .expect("a shape layer");
    let id = shape_items(&moving.get_shape_contents().expect("contents"))[0].id;
    let (from, back) = (mask("From"), mask("Back"));
    moving.add_mask(from.clone()).expect("added");
    moving.add_mask(back.clone()).expect("added");
    moving.toggle_mask_path_key(from.id, ZERO).expect("keyed");
    let two = BridgeRational { num: 2, den: 1 };
    moving
        .set_mask(
            BridgeMask {
                vertices: square(25.0),
                ..from.clone()
            },
            Some(two),
        )
        .expect("keyed further on");
    let copied = moving
        .copy_path_keys(from.id, vec![ZERO, two])
        .expect("copied");
    assert!(moving
        .paste_path_keys(id, copied, vec![ZERO, two], vec![ZERO, two])
        .expect("the art keyed to move"));
    let copied = moving.copy_path_keys(id, vec![ZERO, two]).expect("copied");
    assert!(moving
        .paste_path_keys(back.id, copied, vec![ZERO, two], vec![ZERO, two])
        .expect("pasted back onto a mask"));
    assert_eq!(
        mask_key(&moving, back.id, Rational::new(2, 1).expect("2 s")),
        mask_key(&moving, back.id, Rational::ZERO),
        "each key sits on the art where the art is at its own time"
    );
}
