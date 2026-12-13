use std::borrow::Cow;

use lumit_core::model::{Layer, LayerKind};
use lumit_core::sequence::Clip;
use uuid::Uuid;

use crate::api::BridgeError;

pub(crate) fn layer(native: &Layer) -> Result<Option<Layer>, BridgeError> {
    lumit_core::sequence::placement::as_sequence(native).map_err(|_| BridgeError::InvalidTime)
}

pub(crate) fn find(layer: &Layer, id: Uuid) -> Result<Cow<'_, Clip>, BridgeError> {
    if let LayerKind::Sequence { clips } = &layer.kind {
        return clips
            .iter()
            .find(|c| c.id == id)
            .map(Cow::Borrowed)
            .ok_or(BridgeError::InvalidLayer);
    }
    lumit_core::sequence::placement::from_layer(layer)
        .map_err(|_| BridgeError::InvalidTime)?
        .filter(|c| c.id == id)
        .map(Cow::Owned)
        .ok_or(BridgeError::InvalidLayer)
}

pub(crate) fn footage_at(
    doc: &lumit_core::model::Document,
    layer: &Layer,
    at: lumit_core::time::Rational,
) -> Option<lumit_core::multicam::Shown> {
    let local = at.checked_sub(layer.start_offset.0).ok()?;
    if let LayerKind::Sequence { clips } = &layer.kind {
        let clip = clips
            .iter()
            .filter(|c| c.place_start <= local && local < c.place_end())
            .max_by_key(|c| c.place_start)?;
        return lumit_core::multicam::footage_at(doc, clip, local);
    }
    if at < layer.in_point.0 || at >= layer.out_point.0 {
        return None;
    }
    let clip = lumit_core::sequence::placement::from_layer(layer).ok()??;
    lumit_core::multicam::footage_at(doc, &clip, local)
}
