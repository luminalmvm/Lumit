use super::*;
use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
use lumit_core::markers::Marker;
use lumit_core::ops::Op;
use lumit_core::time::Rational;

fn at(num: i64, den: i64) -> Rational {
    Rational::new(num, den).expect("a time")
}

fn keyed(pairs: [(Rational, f64); 2]) -> Property {
    let keys = pairs.map(|(time, value)| Keyframe {
        time,
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    });
    Property {
        animation: Animation::Keyframed(keys.into()),
        ..Property::zero()
    }
}

fn key_and_mark(row: &LayerReference) {
    row.commit(Op::SetLayerVolume {
        comp: row.comp_id,
        layer: row.layer_id,
        animation: keyed([(at(1, 1), 0.0), (at(2, 1), -6.0)]).animation,
        slot: None,
    })
    .expect("keyed");
    row.commit(Op::SetLayerMarkers {
        comp: row.comp_id,
        layer: row.layer_id,
        markers: vec![Marker::user(Uuid::now_v7(), at(1, 1))],
    })
    .expect("marked");
}

fn held(comp: &CompositionReference, zero: Rational, reads: Rational) {
    let layer = comp.get_layers().expect("layers").remove(0);
    let layer = layer.item().expect("layer");
    let Animation::Keyframed(keys) = &layer.volume_db.animation else {
        panic!("still keyed");
    };
    let offset = layer.start_offset.0;
    assert_eq!(offset, zero);
    for time in [keys[0].time, layer.markers[0].time.0] {
        assert_eq!(time.checked_add(offset).expect("a time"), at(3, 2));
    }
    if let lumit_core::model::LayerKind::Sequence { clips } = &layer.kind {
        assert_eq!(clips[0].source_in, reads);
    } else {
        let local = layer.in_point.0.checked_sub(offset).expect("a time");
        assert_eq!(layer.source_time_at(local.to_f64()), reads.to_f64());
    }
}

#[test]
fn a_layers_keys_and_markers_stay_put_when_its_zero_moves() {
    let half = at(1, 2);
    let (_project, comp, row) = offset_audio_row();
    key_and_mark(&row);
    held(&comp, half, half);
    let clip = row.get_clips().expect("clips").remove(0);
    row.slide_clip(clip.id, 0, false, 0).expect("slid");
    held(&comp, Rational::ZERO, half);

    let (project, comp, layer) = offset_audio_layer();
    key_and_mark(&layer);
    held(&comp, half, half);
    layer
        .commit(Op::SetRetimeProperty {
            comp: layer.comp_id,
            layer: layer.layer_id,
            retime: Some(keyed([(half, 2.0), (at(3, 1), 3.0)])),
        })
        .expect("retimed");
    layer.toggle_retime_property().expect("off");
    held(&comp, at(-1, 1), at(2, 1));
    project.undo().expect("undone");
    held(&comp, half, at(2, 1));
}

#[test]
fn stretch_and_freeze_leave_a_retime_expression_alone() {
    let (_project, comp, _) = offset_audio_row();
    let solid = comp.add_solid_layer(None).expect("solid");
    solid
        .commit(Op::SetRetimeProperty {
            comp: solid.comp_id,
            layer: solid.layer_id,
            retime: Some(Property {
                animation: Animation::Expression("time*2".into()),
                ..Property::zero()
            }),
        })
        .expect("an expression");
    let before = solid.item().expect("layer");
    assert!(solid.stretch(50.0).is_err());
    assert!(solid.freeze_at_playhead(30, 10).is_err());
    assert_eq!(solid.item().expect("layer"), before);
}

#[test]
fn an_expression_keeps_its_language_when_the_rest_is_edited() {
    use lumit_core::expression::script::Language;
    let (_project, layer) = project_with_layer();
    let mut opacity = keyed([(at(0, 1), 20.0), (at(1, 1), 60.0)]);
    opacity.set_animation(Animation::Expression("value + 10".into()));
    opacity.set_expression_language(Language::JavaScript);
    let masks = vec![lumit_core::mask::Mask {
        opacity: opacity.clone(),
        ..lumit_core::mask::Mask::ellipse(0.0, 0.0, 10.0, 10.0)
    }];
    layer
        .commit(Op::SetLayerMasks {
            comp: layer.comp_id,
            layer: layer.layer_id,
            masks,
        })
        .expect("masked");
    let stored = || layer.item().expect("layer").masks.remove(0);

    let mut mask = layer.get_masks().expect("masks").remove(0);
    mask.name = "Face".into();
    layer.set_mask(mask.clone(), None).expect("renamed");
    assert_eq!(stored().opacity, opacity);

    let script = crate::api::effect::BridgeExpressionLanguage::JavaScript;
    mask.feather = BridgeScalar::Expression("2 ** 3".into(), script, None);
    if let BridgeScalar::Expression(_, _, keys) = &mut mask.opacity {
        *keys = Some(Vec::new());
    }
    layer.set_mask(mask, None).expect("edited");
    let after = stored();
    assert_eq!(after.feather.expression_language(), Language::JavaScript);
    assert_eq!(after.opacity.keys_under_expression(), None);
}

#[test]
fn an_expression_on_a_shapes_stroke_leaves_its_art_where_it_is() {
    use crate::api::effect::BridgeExpressionLanguage::Rhai;
    let (project, layer) = project_with_layer();
    let comp = CompositionReference::new(project.id, layer.comp_id());
    let mut item = shape_item("Rectangle", 50.0, 40.0, 30.0);
    item.stroke = item.fill.clone();
    item.stroke_width = BridgeScalar::Static(4.0);
    let anchor = |width: BridgeScalar| {
        let shape = comp
            .add_shape_layer("Art".into(), vec![item.clone()])
            .expect("a shape layer");
        let contents = shape.get_shape_contents().expect("contents");
        let contents = with_first_item(contents, |item| item.stroke_width = width);
        shape.set_shape_contents(contents, None).expect("set");
        let tf = shape.get_transform().expect("transform");
        (tf.anchor_x, tf.anchor_y)
    };
    let still = anchor(BridgeScalar::Static(20.0));
    let driven = anchor(BridgeScalar::Expression("time + 20.0".into(), Rhai, None));
    assert_eq!(driven, still);
    assert_eq!(still.0, BridgeScalar::Static(8.0));
}
