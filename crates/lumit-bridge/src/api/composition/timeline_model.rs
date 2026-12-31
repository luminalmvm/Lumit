use super::*;
use std::collections::BTreeSet;

#[frb(non_opaque)]
pub struct BridgeTimelineControls {
    pub visible: Vec<Uuid>,
    pub reveal: Vec<Uuid>,
}

impl BridgeTimelineControls {
    fn apply(
        &self,
        comp: &lumit_core::model::Composition,
        changes: &mut lumit_core::store::timeline::Changes,
    ) -> Result<(), BridgeError> {
        if self.reveal.is_empty() {
            return Ok(());
        }
        let wanted = self.reveal.iter().copied().collect::<BTreeSet<_>>();
        for layer in &comp.layers {
            if let lumit_core::model::LayerKind::Sequence { clips } = &layer.kind {
                for (i, clip) in clips.iter().enumerate() {
                    if wanted.contains(&clip.id) {
                        changes
                            .entry(layer.id)
                            .or_default()
                            .include_clip(i)
                            .ok_or(BridgeError::ReadFailed)?;
                    }
                }
            }
        }
        Ok(())
    }
}

#[frb(non_opaque)]
pub struct BridgeClipChange {
    pub index: u32,
    pub start: u32,
    pub removed: u32,
    pub total: u32,
}

#[frb(non_opaque)]
pub struct BridgeSourceRate {
    pub source: Uuid,
    pub num: u32,
    pub den: u32,
}

#[frb(non_opaque)]
pub struct BridgeTimelineRead {
    pub rates: Vec<BridgeSourceRate>,
    pub revision: u64,
    pub work_area: Option<(i64, i64)>,
    pub markers: Option<Vec<(BridgeMarker, i64)>>,
    pub beat_grid: Option<crate::api::beats::BridgeBeatGrid>,
    pub is_template: bool,
    pub model_reads: u64,
    pub model: BridgeCompModel,
    pub changes: Option<Vec<BridgeClipChange>>,
}

impl CompositionReference {
    #[frb(sync)]
    pub fn is_node_graph(&self) -> Result<bool, BridgeError> {
        let doc = self.document()?;
        Ok(doc
            .comp(self.id)
            .ok_or(BridgeError::InvalidComp)?
            .graph
            .is_some())
    }

    #[frb(sync)]
    pub fn layer_overview(&self) -> Result<Vec<BridgeLayerEntry>, BridgeError> {
        let proj = self.project()?;
        let state = proj.read().map_err(|_| BridgeError::ReadFailed)?;
        let doc = state.store.snapshot();
        let mut sources = crate::editorial_placement::sources::Sources::drawn(state.path.clone());
        drop(state);
        let comp = doc.comp(self.id).ok_or(BridgeError::InvalidComp)?;
        Ok(comp
            .layers
            .iter()
            .map(|layer| BridgeLayerEntry {
                layer: LayerReference::new(self.project, self.id, layer.id),
                info: crate::api::layer::read::info(
                    self.project,
                    &mut sources,
                    &doc,
                    comp,
                    layer,
                    Some(0..0),
                    None,
                ),
                cut_info: None,
            })
            .collect())
    }

    #[frb(sync)]
    pub fn get_model(&self) -> Result<BridgeCompModel, BridgeError> {
        Ok(self.read_timeline(None, None)?.model)
    }

    #[frb(sync)]
    pub fn read_timeline(
        &self,
        since: Option<u64>,
        controls: Option<BridgeTimelineControls>,
    ) -> Result<BridgeTimelineRead, BridgeError> {
        let proj = self.project()?;
        let state = proj.read().map_err(|_| BridgeError::ReadFailed)?;
        let mut read = state.store.timeline(self.id, since);
        let mut sources = crate::editorial_placement::sources::Sources::drawn(state.path.clone());
        drop(state);
        let doc = read.snapshot;
        let Some(lumit_core::model::ProjectItem::Composition(comp)) = doc.item(self.id) else {
            return Err(BridgeError::InvalidComp);
        };
        if let Some(input) = &controls {
            if since == Some(read.revision) {
                read.changes = Some(Default::default());
            }
            if let Some(changes) = &mut read.changes {
                input.apply(comp, changes)?;
            }
        }
        let visible = controls.map(|i| i.visible.into_iter().collect::<BTreeSet<_>>());
        let mut changes = read.changes.as_ref().map(|_| Vec::new());
        let model_reads = crate::api::model::model_reads();
        let model = BridgeCompModel {
            duration_frames: comp
                .frame_rate
                .frame_at(lumit_core::time::CompTime(comp.duration.0)),
            fps: comp.frame_rate.fps(),
            fps_num: comp.frame_rate.num(),
            fps_den: comp.frame_rate.den(),
            start_frame: comp.frame_rate.frame_at(comp.start_timecode()),
            trimmed: comp.frame_rate.frame_at(comp.trimmed()),
            motion_blur_enabled: comp.motion_blur.enabled,
            background: comp.background.0,
            is_node_graph: comp.graph.is_some(),
            graph_boxes: comp
                .graph
                .iter()
                .flat_map(|graph| graph.nodes.iter())
                .filter_map(|node| match node {
                    lumit_core::comp_graph::GraphNode::Fx(instance) => Some(instance),
                    _ => None,
                })
                .map(|instance| {
                    crate::api::effect::read_instance_info(
                        &crate::api::effect::with_live_inputs(instance, &doc),
                        lumit_core::time::Rational::ZERO,
                        false,
                    )
                })
                .collect(),
            layers: comp
                .layers
                .iter()
                .enumerate()
                .filter(|(_, l)| {
                    read.changes
                        .as_ref()
                        .is_none_or(|rows| rows.contains_key(&l.id))
                })
                .map(|(index, layer)| {
                    let range = match read.changes.as_ref().and_then(|rows| rows.get(&layer.id)) {
                        Some(change) => {
                            let count = match &layer.kind {
                                lumit_core::model::LayerKind::Sequence { clips } => clips.len(),
                                _ => 0,
                            };
                            let end = change
                                .start
                                .checked_add(change.inserted)
                                .filter(|v| *v <= count)
                                .ok_or(BridgeError::ReadFailed)?;
                            if let Some(changes) = &mut changes {
                                changes.push(BridgeClipChange {
                                    index: index as u32,
                                    start: change.start as u32,
                                    removed: change.removed as u32,
                                    total: count as u32,
                                });
                            }
                            (count > 0).then_some(change.start..end)
                        }
                        None => None,
                    };
                    let mut read = |layer: &lumit_core::model::Layer, controls| {
                        crate::api::layer::read::info(
                            self.project,
                            &mut sources,
                            &doc,
                            comp,
                            layer,
                            range.clone(),
                            controls,
                        )
                    };
                    let cut_info = crate::editorial_placement::layer(layer)?
                        .as_ref()
                        .map(|row| Box::new(read(row, None)));
                    Ok(BridgeLayerEntry {
                        layer: LayerReference::new(self.project, self.id, layer.id),
                        info: read(layer, visible.as_ref()),
                        cut_info,
                    })
                })
                .collect::<Result<_, BridgeError>>()?,
            groups: groups::read_groups(comp),
        };
        Ok(BridgeTimelineRead {
            model,
            revision: read.revision,
            work_area: comp
                .work_area
                .map(|(a, b)| (comp.frame_rate.frame_at(a), comp.frame_rate.frame_at(b))),
            markers: read.changes.is_none().then(|| {
                comp.markers
                    .iter()
                    .map(|marker| {
                        (
                            bridge_marker(marker, comp.frame_rate),
                            comp.frame_rate.frame_at(marker.time),
                        )
                    })
                    .collect()
            }),
            beat_grid: comp.beat_grid.map(crate::api::beats::read_grid),
            is_template: comp.is_template(),
            model_reads,
            rates: sources
                .rates()
                .map(|(source, rate)| BridgeSourceRate {
                    source,
                    num: rate.num(),
                    den: rate.den(),
                })
                .collect(),
            changes,
        })
    }
}

#[frb(non_opaque)]
pub struct BridgeSourceSound {
    pub sounding: Vec<Uuid>,
    pub audio_only: Vec<Uuid>,
}

impl CompositionReference {
    pub fn timeline_sound(&self, layers: Vec<Uuid>) -> Result<BridgeSourceSound, BridgeError> {
        use lumit_core::{model::LayerKind, sequence::ClipSource};
        let doc = self.document()?;
        let comp = doc.comp(self.id).ok_or(BridgeError::InvalidComp)?;
        let wanted = layers
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>();
        let mut builder = lumit_render::headless::AudioJobsBuilder::new();
        let mut sounding = Vec::new();
        let mut files = std::collections::BTreeSet::new();
        for layer in comp.layers.iter().filter(|l| wanted.contains(&l.id)) {
            if !builder.layer_has_audio(&doc, layer) {
                continue;
            }
            sounding.push(layer.id);
            match &layer.kind {
                LayerKind::Footage { item } => {
                    files.insert(*item);
                }
                LayerKind::Sequence { clips } => {
                    files.extend(clips.iter().filter(|c| c.audible).filter_map(
                        |c| match c.source {
                            ClipSource::Footage(item) => Some(item),
                            _ => None,
                        },
                    ));
                }
                _ => {}
            }
        }
        let audio_only = files
            .into_iter()
            .filter(|item| builder.sound_without_picture(&doc, *item))
            .collect();
        Ok(BridgeSourceSound {
            sounding,
            audio_only,
        })
    }
}
