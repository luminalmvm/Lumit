use flutter_rust_bridge::frb;
use lumit_core::model::{Layer, LayerKind as K};
use lumit_core::scene_layer::{onto_emitter, SceneLayer};

use crate::api::{
    composition::CompositionReference,
    layer::{BridgeLayerKind, LayerReference},
    BridgeError,
};

#[frb(ignore)]
pub(crate) fn bridge_kind(layer: &Layer) -> BridgeLayerKind {
    if layer.is_bus() {
        return BridgeLayerKind::Bus;
    }
    if layer.audio_only {
        return BridgeLayerKind::Audio;
    }
    match SceneLayer::of(layer) {
        Some(SceneLayer::Particles) => return BridgeLayerKind::Particles,
        Some(SceneLayer::Smoke) => return BridgeLayerKind::Smoke,
        Some(SceneLayer::Cloud) => return BridgeLayerKind::Cloud,
        None => {}
    }
    match &layer.kind {
        K::Footage { .. } => BridgeLayerKind::Footage,
        K::Solid { .. } => BridgeLayerKind::Solid,
        K::Precomp { .. } => BridgeLayerKind::Precomp,
        K::Text { .. } => BridgeLayerKind::Text,
        K::Camera { .. } => BridgeLayerKind::Camera,
        K::Sequence { .. } => BridgeLayerKind::Sequence,
        K::Adjustment => BridgeLayerKind::Adjustment,
        K::Shape { .. } => BridgeLayerKind::Shape,
        K::Null => BridgeLayerKind::NullLayer,
        K::Light { .. } => BridgeLayerKind::Light,
        K::Model { .. } => BridgeLayerKind::Model,
        K::Mesh { .. } => BridgeLayerKind::Mesh,
    }
}

#[frb(ignore)]
pub(crate) fn has_material(layer: &Layer) -> bool {
    let scene = SceneLayer::of(layer);
    layer.switches.three_d
        && (layer.can_adjust() || matches!(scene, Some(SceneLayer::Particles | SceneLayer::Cloud)))
}

impl CompositionReference {
    #[frb(sync)]
    pub fn add_scene_layer(
        &self,
        kind: BridgeLayerKind,
        row: Option<u32>,
    ) -> Result<LayerReference, BridgeError> {
        let (kind, name) = match kind {
            BridgeLayerKind::Particles => (SceneLayer::Particles, "Particles"),
            BridgeLayerKind::Smoke => (SceneLayer::Smoke, "Smoke and fire"),
            BridgeLayerKind::Cloud => (SceneLayer::Cloud, "Cloud"),
            _ => return Err(BridgeError::InvalidLayer),
        };
        let layer = kind
            .make(&*self.composition()?, name.into())
            .ok_or(BridgeError::UnknownEffectName)?;
        self.add_at(layer, row)
    }
}

impl LayerReference {
    #[frb(sync)]
    pub fn stand_on_emitter(&self, at_frame: i64) -> Result<bool, BridgeError> {
        let layer = self.item()?;
        let comp = self.composition()?;
        let at_frame = lumit_core::group::retime::shown_frame(&comp, layer.id, at_frame);
        let at = comp
            .frame_rate
            .time_of_frame(at_frame.max(0))
            .and_then(|t| t.delta(layer.start_offset))
            .map_err(|_| BridgeError::InvalidTime)?;
        let ops: Vec<_> = onto_emitter(&layer, at.0.to_f64())
            .into_iter()
            .map(|(prop, to)| lumit_core::ops::Op::SetTransformProperty {
                comp: self.comp_id,
                layer: self.layer_id,
                prop,
                animation: lumit_core::anim::Animation::Static(to),
            })
            .collect();
        if ops.is_empty() {
            return Ok(false);
        }
        self.commit(lumit_core::ops::Op::Batch { ops })?;
        Ok(true)
    }
}
