use crate::api::{layer::BridgeShapeItem, BridgeError};
use lumit_core::anim::Property;
use lumit_core::model::{Composition, Layer, LayerKind, TransformGroup};
use lumit_core::shape::modifier::ShapeEntry;
use lumit_core::time::Rational;

pub(crate) fn layer(
    comp: &Composition,
    name: String,
    contents: &[BridgeShapeItem],
) -> Result<Layer, BridgeError> {
    if contents.is_empty() || contents.iter().any(|item| item.vertices.len() < 2) {
        return Err(BridgeError::EmptyPath);
    }
    let items = contents
        .iter()
        .map(|item| item.write_item(Rational::ZERO).map(ShapeEntry::Item))
        .collect::<Result<Vec<_>, _>>()?;
    let (x, y, _, _) =
        lumit_core::shape::contents_bounds(&items, 0.0).ok_or(BridgeError::EmptyPath)?;
    Ok(crate::edits::base_layer(
        name,
        LayerKind::Shape { contents: items },
        comp.duration.0,
        TransformGroup {
            position_x: Property::fixed(x),
            position_y: Property::fixed(y),
            ..TransformGroup::default()
        },
    ))
}
