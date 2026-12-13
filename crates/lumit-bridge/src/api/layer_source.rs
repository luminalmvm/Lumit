//! Pointing a layer at a different source, keeping everything else on it.

use flutter_rust_bridge::frb;
use lumit_core::anim::Animation;
use lumit_core::edits::layers::Selection;
use lumit_core::model::{Composition, Document, LayerKind, ProjectItem, TransformProp};
use lumit_core::ops::{Op, OpError};
use std::path::Path;
use uuid::Uuid;

use crate::api::{
    composition::CompositionReference,
    layer::LayerReference,
    project_item::{item_reference, ItemReference},
    BridgeError,
};

struct Targets<'a> {
    doc: &'a Document,
    comp: &'a Composition,
    file: Option<&'a Path>,
    picture: bool,
    sound: bool,
}

impl<'a> Targets<'a> {
    fn new(
        doc: &'a Document,
        file: Option<&'a Path>,
        selected: &Selection<'a>,
    ) -> Result<Self, BridgeError> {
        if selected.rows.is_empty()
            || selected
                .rows
                .iter()
                .any(|(_, l)| source_of(&l.kind).is_none())
        {
            return Err(BridgeError::NotConvertible);
        }
        Ok(Self {
            doc,
            comp: selected.composition,
            file,
            picture: selected.rows.iter().any(|(_, l)| !l.audio_only),
            sound: selected.rows.iter().any(|(_, l)| l.audio_only),
        })
    }

    fn source(&self, item: &ProjectItem) -> Result<LayerKind, BridgeError> {
        match item {
            ProjectItem::Solid(s) if !self.sound => Ok(LayerKind::Solid { def: s.id }),
            ProjectItem::Composition(c) if !item.is_private_artwork() => {
                if self.doc.would_nest_itself(self.comp.id, c.id) {
                    return Err(BridgeError::OpError(OpError::NestingLoop));
                }
                if self.sound
                    && !crate::editorial_placement::composition_has_audio(self.doc, self.comp, c)
                {
                    return Err(BridgeError::NotConvertible);
                }
                Ok(LayerKind::Precomp { comp: c.id })
            }
            ProjectItem::Footage(f) if !lumit_scene::is_model(f.media.on_disk()) => {
                let source = crate::editorial_placement::sources::Source::footage(self.file, f);
                if (self.picture && !source.picture()) || (self.sound && !source.accepts_sound()) {
                    return Err(BridgeError::NotConvertible);
                }
                Ok(LayerKind::Footage { item: f.id })
            }
            _ => Err(BridgeError::NotConvertible),
        }
    }
}

impl CompositionReference {
    #[frb(sync)]
    pub fn replacement_sources(
        &self,
        layers: Vec<Uuid>,
    ) -> Result<Vec<(ItemReference, String)>, BridgeError> {
        let project = self.project()?;
        let state = project.read().map_err(|_| BridgeError::ReadFailed)?;
        let doc = state.store.snapshot();
        let file = state.path.clone();
        drop(state);
        let comp = doc.comp(self.id).ok_or(BridgeError::InvalidComp)?;
        let selected = Selection::resolve(comp, &layers, false).map_err(BridgeError::OpError)?;
        let targets = Targets::new(&doc, file.as_deref(), &selected)?;
        Ok(doc
            .project_items()
            .filter(|item| matches!(item, ProjectItem::Folder(_)) || targets.source(item).is_ok())
            .map(|item| {
                (
                    item_reference(self.project_id(), item),
                    item.name().to_owned(),
                )
            })
            .collect())
    }
}

pub(super) fn replacement(
    target: &CompositionReference,
    doc: &Document,
    selected: &Selection<'_>,
    item: &ItemReference,
) -> Result<Vec<Op>, BridgeError> {
    let source = doc.item(item.item_id()).ok_or(BridgeError::InvalidItem)?;
    if item_reference(target.project_id(), source) != *item {
        return Err(BridgeError::InvalidItem);
    }
    let project = target.project()?;
    let file = project
        .read()
        .map_err(|_| BridgeError::ReadFailed)?
        .path
        .clone();
    let targets = Targets::new(doc, file.as_deref(), selected)?;
    let kind = targets.source(source)?;
    let comp = selected.composition;
    let new_size = size_of(file.as_deref(), doc, comp, &kind);
    let mut ops = Vec::new();
    for &(_, layer) in &selected.rows {
        let was = source_of(&layer.kind);
        if was == Some(source.id()) {
            continue;
        }
        ops.push(Op::SetLayerKind {
            comp: comp.id,
            layer: layer.id,
            kind: Box::new(kind.clone()),
        });
        let inputs = match kind {
            LayerKind::Precomp { comp } => crate::edits::graph_inputs_for(doc, comp),
            _ => None,
        };
        if layer.graph_inputs.is_some() || inputs.is_some() {
            ops.push(Op::SetLayerGraphInputs {
                comp: comp.id,
                layer: layer.id,
                inputs: inputs.map(Box::new),
            });
        }
        if !layer.audio_only && layer.switches.audible && !matches!(kind, LayerKind::Solid { .. }) {
            ops.push(Op::SetLayerAudible {
                comp: comp.id,
                layer: layer.id,
                audible: false,
            });
        }
        if was.and_then(|id| doc.item(id)).map(|i| i.name()) == Some(layer.name.as_str()) {
            ops.push(Op::RenameLayer {
                comp: comp.id,
                layer: layer.id,
                name: source.name().to_owned(),
            });
        }
        let sizes = (size_of(file.as_deref(), doc, comp, &layer.kind), new_size);
        if let (Some((from_w, from_h)), Some((to_w, to_h))) = sizes {
            let tr = &layer.transform;
            for (prop, property, k) in [
                (TransformProp::AnchorX, &tr.anchor_x, to_w / from_w),
                (TransformProp::AnchorY, &tr.anchor_y, to_h / from_h),
            ] {
                if (k - 1.0).abs() < 1e-9 || !k.is_finite() {
                    continue;
                }
                if !matches!(property.animation, Animation::Expression(_)) {
                    let mut animation = property.animation.clone();
                    animation.scale_values(k);
                    ops.push(Op::SetTransformProperty {
                        comp: comp.id,
                        layer: layer.id,
                        prop,
                        animation,
                    });
                }
            }
        }
        if matches!(kind, LayerKind::Solid { .. }) && layer.retime.is_some() {
            let reference = LayerReference::new(target.project_id(), comp.id, layer.id);
            ops.push(reference.unretime_op(
                layer,
                Op::SetRetimeProperty {
                    comp: comp.id,
                    layer: layer.id,
                    retime: None,
                },
            ));
        }
    }
    Ok(ops)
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
    file: Option<&Path>,
    doc: &Document,
    comp: &Composition,
    kind: &LayerKind,
) -> Option<(f64, f64)> {
    let (w, h) = match kind {
        LayerKind::Footage { item } => {
            let Some(lumit_core::model::ProjectItem::Footage(f)) = doc.item(*item) else {
                return None;
            };
            let (_, w, h) =
                crate::editorial_placement::sources::Source::footage(file, f).span_and_size(comp);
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
