use lumit_core::expression::content::shape_corners;
use lumit_core::model::Document;
use lumit_core::shape::masks_on_art;

use super::layers::shift;

pub(super) fn settle(doc: &mut Document) {
    for (comp, id, (x, y)) in shape_corners(doc) {
        let Some(comp) = doc.comp_mut(comp) else {
            continue;
        };
        for layer in &mut comp.layers {
            if layer.id == id {
                shift(&mut layer.transform.anchor_x, x);
                shift(&mut layer.transform.anchor_y, y);
                if let Some(masks) = masks_on_art(&layer.masks, (-x, -y)) {
                    layer.masks = masks;
                }
            } else if layer.parent == Some(id) {
                shift(&mut layer.transform.position_x, x);
                shift(&mut layer.transform.position_y, y);
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use lumit_core::anim::{Animation, Property};
    use lumit_core::edits::{base_layer, new_comp_ops, null_layer, CompSettings};
    use lumit_core::mask::Mask;
    use lumit_core::model::{LayerKind, LinearColour, TransformGroup};
    use lumit_core::shape::{modifier::ShapeEntry, ShapeItem};

    use super::*;

    #[test]
    fn a_shape_another_layer_sizes_keeps_its_place() {
        let mut doc = Document::new();
        let (id, ops) = new_comp_ops(&doc, CompSettings::default(), None);
        for op in &ops {
            lumit_core::ops::apply(&mut doc, op).unwrap();
        }
        let comp = doc.comp_mut(id).unwrap();
        let mut rig = null_layer(comp);
        rig.name = "Rig".into();
        rig.transform.position_x = Property::fixed(20.0);
        let path = Mask::rectangle(50.0, 40.0, 30.0, 30.0).path;
        let mut item = ShapeItem::filled("Box", path, LinearColour([1.0; 4]));
        item.stroke = item.fill.clone();
        item.stroke_width = Property::zero();
        item.stroke_width
            .set_animation(Animation::Expression("layer(\"Rig\").x".into()));
        let contents = vec![ShapeEntry::Item(item)];
        let (x, y) = super::super::shapes::origin(&contents).unwrap();
        let place = TransformGroup {
            anchor_x: Property::fixed(x),
            anchor_y: Property::fixed(y),
            ..TransformGroup::default()
        };
        let kind = LayerKind::Shape { contents };
        let mut shape = base_layer("Shape".into(), kind, comp.duration.0, place);
        shape.masks = vec![Mask::rectangle(50.0 + x, 40.0 + y, 30.0, 30.0)];
        let mut child = null_layer(comp);
        child.parent = Some(shape.id);
        child.transform.position_x = Property::fixed(x);
        comp.layers = vec![shape, child, rig];

        settle(&mut doc);

        let layers = &doc.comp(id).unwrap().layers;
        let at = |p: &Property| p.value_at(0.0);
        let anchor = &layers[0].transform;
        assert_eq!((at(&anchor.anchor_x), at(&anchor.anchor_y)), (-40.0, -30.0));
        assert_eq!(layers[0].masks[0].path.vertices[0].pos, (10.0, 10.0));
        assert_eq!(at(&layers[1].transform.position_x), -40.0);
    }
}
