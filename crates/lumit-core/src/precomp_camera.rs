use uuid::Uuid;

use crate::model::{Composition, Layer, LayerKind};

pub const FIELD: &str = "camera";

#[must_use]
pub fn selected(layer: &Layer) -> Option<Uuid> {
    Uuid::parse_str(layer.extra.get(FIELD)?.as_str()?).ok()
}

pub fn set(layer: &mut Layer, camera: Option<Uuid>) {
    if let Some(id) = camera {
        layer.extra.insert(FIELD.into(), id.to_string().into());
    } else {
        layer.extra.remove(FIELD);
    }
}

#[must_use]
pub fn chosen<'a>(nested: &'a Composition, layer: &Layer) -> Option<&'a Layer> {
    let id = selected(layer)?;
    nested
        .layers
        .iter()
        .find(|l| l.id == id && matches!(l.kind, LayerKind::Camera { .. }))
}

pub(crate) fn active(layer: &Layer, t: f64) -> bool {
    let LayerKind::Camera { options, .. } = &layer.kind else {
        return false;
    };
    options.placed.unwrap_or_else(|| {
        layer.switches.visible && t >= layer.in_point.0.to_f64() && t < layer.out_point.0.to_f64()
    })
}

pub(crate) fn apply(nested: &mut Composition, camera: Uuid) {
    for layer in &mut nested.layers {
        if let LayerKind::Camera { options, .. } = &mut layer.kind {
            options.placed = Some(layer.id == camera);
        }
    }
}
