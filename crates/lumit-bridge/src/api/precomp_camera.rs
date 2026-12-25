use flutter_rust_bridge::frb;
use lumit_core::model::LayerKind;
use lumit_core::ops::Op;
use uuid::Uuid;

use crate::api::{layer::LayerReference, BridgeError};

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgePrecompCamera {
    pub id: Option<Uuid>,
    pub name: String,
}

pub(crate) fn selection(
    doc: &lumit_core::model::Document,
    layer: &lumit_core::model::Layer,
) -> Option<BridgePrecompCamera> {
    let LayerKind::Precomp { comp } = layer.kind else {
        return None;
    };
    let nested = doc.comp(comp)?;
    let chosen = lumit_core::precomp_camera::chosen(nested, layer);
    if chosen.is_none()
        && !nested
            .layers
            .iter()
            .any(|l| matches!(l.kind, LayerKind::Camera { .. }))
    {
        return None;
    }
    Some(BridgePrecompCamera {
        id: chosen.map(|l| l.id),
        name: chosen.map_or_else(String::new, |l| l.name.clone()),
    })
}

impl LayerReference {
    #[frb(sync)]
    pub fn precomp_cameras(&self) -> Result<Vec<BridgePrecompCamera>, BridgeError> {
        let doc = self.document()?;
        let layer = doc
            .comp(self.comp_id)
            .and_then(|c| c.layers.iter().find(|l| l.id == self.layer_id))
            .ok_or(BridgeError::InvalidLayer)?;
        let LayerKind::Precomp { comp } = layer.kind else {
            return Err(BridgeError::InvalidLayer);
        };
        let nested = doc.comp(comp).ok_or(BridgeError::InvalidComp)?;
        Ok(nested
            .layers
            .iter()
            .filter(|l| matches!(l.kind, LayerKind::Camera { .. }))
            .map(|l| BridgePrecompCamera {
                id: Some(l.id),
                name: l.name.clone(),
            })
            .collect())
    }

    #[frb(sync)]
    pub fn set_precomp_camera(&self, camera: Option<Uuid>) -> Result<(), BridgeError> {
        self.commit(Op::SetLayerCamera {
            comp: self.comp_id,
            layer: self.layer_id,
            camera,
        })
    }
}
