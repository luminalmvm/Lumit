//! Pointing a layer at a different source, keeping everything else on it.

use flutter_rust_bridge::frb;
use lumit_core::anim::remapped;
use lumit_core::model::{Composition, Document, LayerKind, TransformProp};
use lumit_core::ops::Op;
use uuid::Uuid;

use crate::api::{
    composition::CompositionReference, layer::LayerReference, project_item::ItemReference,
    BridgeError,
};

impl LayerReference {
    /// Whether this layer can take another source: footage, a solid or a
    /// precomp.
    #[frb(sync)]
    pub fn can_replace_source(&self) -> Result<bool, BridgeError> {
        Ok(matches!(
            self.item()?.kind,
            LayerKind::Footage { .. } | LayerKind::Solid { .. } | LayerKind::Precomp { .. }
        ))
    }

    /// Whether this layer can take `item` as its source, so a menu offers only
    /// what works: a picture layer wants a picture, a sound layer wants sound,
    /// and a composition can't hold itself. Probes the file, so ask as a menu
    /// opens.
    #[frb(sync)]
    pub fn can_take_source(&self, item: &ItemReference) -> Result<bool, BridgeError> {
        if !self.can_replace_source()? {
            return Ok(false);
        }
        let layer = self.item()?;
        let doc = self.document()?;
        let footage = match item {
            ItemReference::Folder(_) => return Ok(false),
            ItemReference::Solid(_) => return Ok(!layer.audio_only),
            ItemReference::Composition(c) => {
                return Ok(c.id != self.comp_id
                    && doc
                        .comp(c.id)
                        .is_some_and(|inner| !crate::edits::nests(&doc, inner, self.comp_id)))
            }
            ItemReference::Footage(f) => match doc.item(f.id) {
                Some(lumit_core::model::ProjectItem::Footage(footage)) => footage,
                _ => return Ok(false),
            },
        };
        // A model is drawn by a kind of its own.
        if lumit_scene::is_model(footage.media.on_disk()) {
            return Ok(false);
        }
        let proj = self.project()?;
        let state = proj.read().map_err(|_| BridgeError::ReadFailed)?;
        Ok(if layer.audio_only {
            has_sound(&state, footage)
        } else {
            CompositionReference::has_picture(&state, footage)
        })
    }

    /// Point this layer at `item`, keeping its transform, keys, masks, effects
    /// and markers. An anchor keeps its place on the picture as the size
    /// changes, a name that was the old source's follows the new one, and a
    /// Retime goes when the layer becomes a solid, which has no time to remap.
    /// Returns whether it did. One undo step.
    #[frb(sync)]
    pub fn set_source_item(&self, item: &ItemReference) -> Result<bool, BridgeError> {
        if !self.can_take_source(item)? {
            return Err(BridgeError::NotConvertible);
        }
        let layer = self.item()?;
        let comp = self.composition()?;
        let doc = self.document()?;
        let kind = match item {
            ItemReference::Footage(f) => LayerKind::Footage { item: f.id },
            ItemReference::Solid(s) => LayerKind::Solid { def: s.id },
            ItemReference::Composition(c) => LayerKind::Precomp { comp: c.id },
            ItemReference::Folder(_) => return Err(BridgeError::InvalidItem),
        };
        let new_id = source_of(&kind);
        let mut ops = vec![Op::SetLayerKind {
            comp: self.comp_id,
            layer: self.layer_id,
            kind: Box::new(kind.clone()),
        }];
        let was = source_of(&layer.kind);
        if was.and_then(|id| doc.item(id)).map(|i| i.name()) == Some(layer.name.as_str()) {
            if let Some(name) = new_id.and_then(|id| doc.item(id)).map(|i| i.name()) {
                ops.push(Op::RenameLayer {
                    comp: self.comp_id,
                    layer: self.layer_id,
                    name: name.to_string(),
                });
            }
        }
        let sizes = {
            let proj = self.project()?;
            let state = proj.read().map_err(|_| BridgeError::ReadFailed)?;
            (
                size_of(&state, &doc, &comp, &layer.kind),
                size_of(&state, &doc, &comp, &kind),
            )
        };
        if let (Some((from_w, from_h)), Some((to_w, to_h))) = sizes {
            let tr = &layer.transform;
            let still = |p: &lumit_core::anim::Property, k: f64| match p.animation {
                lumit_core::anim::Animation::Static(v) => v * (1.0 - k),
                _ => 0.0,
            };
            ops.extend(lumit_core::ops::children_moved_back(
                &comp,
                self.layer_id,
                (
                    still(&tr.anchor_x, to_w / from_w),
                    still(&tr.anchor_y, to_h / from_h),
                ),
            ));
            for (prop, property, k) in [
                (TransformProp::AnchorX, &tr.anchor_x, to_w / from_w),
                (TransformProp::AnchorY, &tr.anchor_y, to_h / from_h),
            ] {
                if (k - 1.0).abs() < 1e-9 || !k.is_finite() {
                    continue;
                }
                if let Some(animation) = remapped(&property.animation, k, 0.0) {
                    ops.push(Op::SetTransformProperty {
                        comp: self.comp_id,
                        layer: self.layer_id,
                        prop,
                        animation,
                    });
                }
            }
        }
        if matches!(kind, LayerKind::Solid { .. }) && layer.retime.is_some() {
            ops.push(self.unretime_op(
                &layer,
                Op::SetRetimeProperty {
                    comp: self.comp_id,
                    layer: self.layer_id,
                    retime: None,
                },
            ));
        }
        let placed = match kind {
            LayerKind::Precomp { comp } => crate::edits::graph_inputs_for(&doc, comp),
            _ => None,
        };
        let graph = lumit_core::comp_graph::NODE_GRAPH;
        let had = layer.graph_inputs.as_ref();
        let had = had.is_some_and(|i| i.effect.match_name == graph);
        if was != new_id && (placed.is_some() || had) {
            ops.push(Op::SetLayerGraphInputs {
                comp: self.comp_id,
                layer: self.layer_id,
                inputs: placed.map(Box::new),
            });
        }
        let streams = match kind {
            LayerKind::Footage { item } => {
                let proj = self.project()?;
                let state = proj.read().map_err(|_| BridgeError::ReadFailed)?;
                let count = match doc.item(item) {
                    Some(lumit_core::model::ProjectItem::Footage(f)) => {
                        crate::streams::of_item(&state, f).len()
                    }
                    _ => 0,
                };
                crate::streams::kept(&layer.audio_streams, count)
            }
            _ => layer.audio_streams.clone(),
        };
        if streams != layer.audio_streams {
            ops.push(Op::SetLayerAudioStreams {
                comp: self.comp_id,
                layer: self.layer_id,
                streams,
            });
        }
        self.commit(Op::Batch { ops })?;
        Ok(true)
    }
}

/// Whether a footage item's file carries sound. One that can't be read is
/// given the benefit of the doubt, as [`CompositionReference::has_picture`]
/// gives it.
fn has_sound(
    state: &crate::api::state::LumitBridgeState,
    footage: &lumit_core::model::FootageItem,
) -> bool {
    #[cfg(feature = "media")]
    {
        let Some(src) = crate::api::footage::FootageReference::resolve_source(state, footage)
        else {
            return true;
        };
        crate::probe::ensure_probed(&src).is_none_or(|p| p.audio_streams().next().is_some())
    }

    #[cfg(not(feature = "media"))]
    {
        let _ = (state, footage);
        true
    }
}

/// The project item a layer of this kind shows.
fn source_of(kind: &LayerKind) -> Option<Uuid> {
    match kind {
        LayerKind::Footage { item } => Some(*item),
        LayerKind::Solid { def } => Some(*def),
        LayerKind::Precomp { comp } => Some(*comp),
        _ => None,
    }
}

/// How big a picture this kind of layer has, in its own pixels.
fn size_of(
    state: &crate::api::state::LumitBridgeState,
    doc: &Document,
    comp: &Composition,
    kind: &LayerKind,
) -> Option<(f64, f64)> {
    let (w, h) = match kind {
        LayerKind::Footage { item } => {
            let Some(lumit_core::model::ProjectItem::Footage(f)) = doc.item(*item) else {
                return None;
            };
            let (_, w, h) = CompositionReference::footage_span_and_size(state, f, comp);
            (w, h)
        }
        LayerKind::Solid { def } => {
            let s = doc.solid(*def)?;
            (f64::from(s.width), f64::from(s.height))
        }
        LayerKind::Precomp { comp } => {
            let c = doc.comp(*comp)?;
            (f64::from(c.width), f64::from(c.height))
        }
        _ => return None,
    };
    (w > 0.0 && h > 0.0).then_some((w, h))
}
