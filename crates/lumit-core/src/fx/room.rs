use crate::model::{Layer, LayerKind};

#[must_use]
pub fn wanted(layer: &Layer) -> bool {
    layer.switches.effect_room
        && layer.switches.fx
        && matches!(layer.kind, LayerKind::Shape { .. } | LayerKind::Text { .. })
        && layer.effects.iter().any(|e| e.enabled)
}
