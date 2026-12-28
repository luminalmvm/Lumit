//! Pointing a layer at a different source, keeping everything else on it.

use flutter_rust_bridge::frb;
use lumit_core::anim::remapped;
use lumit_core::edits::layers::Selection;
use lumit_core::model::{Composition, Document, Layer, LayerKind, ProjectItem, TransformProp};
use lumit_core::ops::{Op, OpError};
use lumit_core::planes::sources;
use lumit_core::sequence::{Clip, ClipSource};
use lumit_core::time::Rational;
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
                .any(|(_, l)| sources::item(doc, l).is_none())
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

use crate::api::project::ProjectReference;
use std::collections::HashSet;
pub struct BridgeSourceChoice {
    pub item: ItemReference,
    pub name: String,
    pub depth: u32,
    pub current: bool,
}

impl ProjectReference {
    #[frb(sync)]
    pub fn source_choices(
        &self,
        layers: Vec<LayerReference>,
    ) -> Result<Vec<BridgeSourceChoice>, BridgeError> {
        let state = self.state()?;
        let state = state.read().map_err(|_| BridgeError::ReadFailed)?;
        let doc = state.store.snapshot();
        let mut into = Vec::with_capacity(layers.len());
        for layer in &layers {
            let Some(it) = doc
                .comp(layer.comp_id)
                .and_then(|c| c.layers.iter().find(|l| l.id == layer.layer_id))
            else {
                return Ok(Vec::new());
            };
            if it.switches.locked || sources::item(&doc, it).is_none() {
                return Ok(Vec::new());
            }
            into.push((layer.comp_id, it));
        }
        let mut choices = Choices {
            pictures: into.iter().any(|(_, l)| !l.audio_only),
            sounds: into.iter().any(|(_, l)| l.audio_only),
            comps: into.iter().map(|(comp, _)| *comp).collect(),
            current: into.first().and_then(|(_, l)| sources::item(&doc, l)),
            project: self.id,
            state: &state,
            doc: &doc,
            inside: Vec::new(),
            rows: Vec::new(),
        };
        let filed: HashSet<Uuid> = doc
            .items
            .iter()
            .filter_map(|i| match i {
                ProjectItem::Folder(f) => Some(&f.children),
                _ => None,
            })
            .flatten()
            .copied()
            .collect();
        for item in doc.items.iter().filter(|i| !filed.contains(&i.id())) {
            choices.add(item);
        }
        Ok(choices.rows)
    }
}

struct Choices<'a> {
    pictures: bool,
    sounds: bool,
    comps: HashSet<Uuid>,
    current: Option<Uuid>,
    project: Uuid,
    state: &'a crate::api::state::LumitBridgeState,
    doc: &'a Document,
    inside: Vec<Uuid>,
    rows: Vec<BridgeSourceChoice>,
}

impl Choices<'_> {
    fn add(&mut self, item: &ProjectItem) {
        if item.is_private_artwork() {
            return;
        }
        let folder = match item {
            ProjectItem::Folder(f) if self.inside.contains(&f.id) => return,
            ProjectItem::Folder(f) => Some(f),
            _ if self.takes(item) => None,
            _ => return,
        };
        self.rows.push(BridgeSourceChoice {
            item: item_reference(self.project, item),
            name: item.name().to_string(),
            depth: self.inside.len() as u32,
            current: self.current == Some(item.id()),
        });
        let Some(folder) = folder else {
            return;
        };
        let before = self.rows.len();
        self.inside.push(folder.id);
        for child in folder.children.iter().filter_map(|id| self.doc.item(*id)) {
            self.add(child);
        }
        self.inside.pop();
        if self.rows.len() == before {
            self.rows.pop();
        }
    }

    fn takes(&self, item: &ProjectItem) -> bool {
        match item {
            ProjectItem::Folder(_) => false,
            _ if self.comps.is_empty() => true,
            ProjectItem::Solid(_) => !self.sounds,
            ProjectItem::Composition(c) => self.comps.iter().all(|outer| {
                !self.doc.would_nest_itself(*outer, c.id)
                    && (!self.sounds
                        || self.doc.comp(*outer).is_some_and(|parent| {
                            crate::editorial_placement::composition_has_audio(self.doc, parent, c)
                        }))
            }),
            ProjectItem::Footage(f) => {
                !lumit_scene::is_model(f.media.on_disk())
                    && picture_and_sound_if_read(self.state, f).is_none_or(|(picture, sound)| {
                        (!self.pictures || picture) && (!self.sounds || sound)
                    })
            }
        }
    }
}

fn picture_and_sound_if_read(
    state: &crate::api::state::LumitBridgeState,
    footage: &lumit_core::model::FootageItem,
) -> Option<(bool, bool)> {
    #[cfg(feature = "media")]
    {
        let missing = footage.media.absolute_path.is_empty();
        if missing {
            return None;
        }
        let src = crate::api::footage::FootageReference::resolve_source(state, footage)?;
        let info = crate::probe::held(src)?;
        let sound = info.audio_streams().next().is_some();
        Some((info.has_picture(), sound))
    }

    #[cfg(not(feature = "media"))]
    {
        let _ = (state, footage);
        None
    }
}

#[cfg(test)]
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
    let new_size = size_of(file.as_deref(), comp, source);
    let streams = match source {
        ProjectItem::Footage(f) => {
            crate::editorial_placement::sources::Source::footage(file.as_deref(), f)
                .streams()
                .len()
        }
        _ => 0,
    };
    let mut ops = Vec::new();
    for &(_, layer) in &selected.rows {
        let was = sources::item(doc, layer).and_then(|id| doc.item(id));
        if was.map(ProjectItem::id) == Some(source.id()) {
            continue;
        }
        let inputs = match kind {
            LayerKind::Precomp { comp } => crate::edits::graph_inputs_for(doc, comp),
            _ => None,
        };
        let old_size = was.and_then(|item| size_of(file.as_deref(), comp, item));
        if let LayerKind::Sequence { clips } = &layer.kind {
            let canvas = (f64::from(comp.width), f64::from(comp.height));
            let swap = |clip| {
                let mut next = swapped(clip, &kind, streams)?;
                next.inputs.clone_from(&inputs);
                if clip.placement.is_some() {
                    next.resize_picture(new_size.unwrap_or(canvas), canvas);
                }
                Some(next)
            };
            let clips: Option<Vec<Clip>> = clips.iter().map(swap).collect();
            ops.push(Op::SetSequenceClips {
                comp: comp.id,
                layer: layer.id,
                clips: clips.ok_or(BridgeError::NotConvertible)?,
            });
        } else {
            ops.push(Op::SetLayerKind {
                comp: comp.id,
                layer: layer.id,
                kind: Box::new(kind.clone()),
            });
            let graph = lumit_core::comp_graph::NODE_GRAPH;
            let had = (layer.graph_inputs.as_ref()).is_some_and(|i| i.effect.match_name == graph);
            if had || inputs.is_some() {
                ops.push(Op::SetLayerGraphInputs {
                    comp: comp.id,
                    layer: layer.id,
                    inputs: inputs.map(Box::new),
                });
            }
            if let LayerKind::Footage { .. } = kind {
                let streams = crate::streams::kept(&layer.audio_streams, streams);
                if streams != layer.audio_streams {
                    ops.push(Op::SetLayerAudioStreams {
                        comp: comp.id,
                        layer: layer.id,
                        streams,
                    });
                }
            }
            if targets.sound
                && !layer.audio_only
                && layer.switches.audible
                && !matches!(kind, LayerKind::Solid { .. })
            {
                ops.push(Op::SetLayerAudible {
                    comp: comp.id,
                    layer: layer.id,
                    audible: false,
                });
            }
        }
        if was.map(ProjectItem::name) == Some(layer.name.as_str()) {
            ops.push(Op::RenameLayer {
                comp: comp.id,
                layer: layer.id,
                name: source.name().to_owned(),
            });
        }
        let sizes = (old_size, new_size);
        if let ((Some((from_w, from_h)), Some((to_w, to_h))), false) = (sizes, placed(layer)) {
            let tr = &layer.transform;
            let still = |p: &lumit_core::anim::Property, k: f64| match p.animation {
                lumit_core::anim::Animation::Static(v) => v * (1.0 - k),
                _ => 0.0,
            };
            ops.extend(lumit_core::ops::reshape::children_moved_back(
                comp,
                layer.id,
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

fn placed(layer: &Layer) -> bool {
    matches!(&layer.kind, LayerKind::Sequence { clips } if clips.iter().any(|c| c.placement.is_some()))
}

fn swapped(clip: &Clip, kind: &LayerKind, streams: usize) -> Option<Clip> {
    let source = match kind {
        LayerKind::Footage { item } => ClipSource::Footage(*item),
        LayerKind::Precomp { comp } => ClipSource::Comp(*comp),
        LayerKind::Solid { def } => ClipSource::Solid(*def),
        _ => return None,
    };
    let mut next = clip.replace_source(source, Rational::ZERO)?;
    match source {
        ClipSource::Footage(_) => {
            next.audio_streams = crate::streams::kept(&clip.audio_streams, streams);
        }
        ClipSource::Solid(_) if clip.retime.is_some() => {
            next.retime = None;
            next.source_out = clip.source_in.checked_add(clip.place_duration).ok()?;
        }
        _ => {}
    }
    Some(next)
}

/// How big a picture this item has, in its own pixels.
fn size_of(file: Option<&Path>, comp: &Composition, item: &ProjectItem) -> Option<(f64, f64)> {
    let (w, h) = match item {
        ProjectItem::Footage(f) => {
            let (_, w, h) =
                crate::editorial_placement::sources::Source::footage(file, f).span_and_size(comp);
            (w, h)
        }
        ProjectItem::Solid(s) => (f64::from(s.width), f64::from(s.height)),
        ProjectItem::Composition(c) => (f64::from(c.width), f64::from(c.height)),
        _ => return None,
    };
    (w > 0.0 && h > 0.0).then_some((w, h))
}
