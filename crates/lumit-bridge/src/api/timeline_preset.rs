use crate::api::composition::{BridgeCompSettings, CompositionReference};
use crate::api::project::ProjectReference;
use crate::api::BridgeError;
use flutter_rust_bridge::frb;
use lumit_core::model::{Document, LayerKind, ProjectItem};
use lumit_core::ops::Op;
use std::collections::HashSet;
use uuid::Uuid;

#[frb(non_opaque)]
pub struct BridgeCompositionKind {
    pub id: Uuid,
    pub timeline: bool,
    pub node_graph: bool,
    pub multicam: bool,
}

fn next_name(doc: &Document) -> String {
    let names: HashSet<_> = doc.project_items().map(ProjectItem::name).collect();
    let mut number = 1;
    loop {
        let name = format!("Timeline {number}");
        if !names.contains(name.as_str()) {
            return name;
        }
        number += 1;
    }
}

impl ProjectReference {
    #[frb(sync)]
    pub fn composition_kinds(&self) -> Result<Vec<BridgeCompositionKind>, BridgeError> {
        let state = self.state()?;
        let doc = state
            .read()
            .map_err(|_| BridgeError::ReadFailed)?
            .store
            .snapshot();
        Ok(doc
            .project_compositions()
            .map(|c| BridgeCompositionKind {
                id: c.id,
                timeline: c.is_timeline(),
                node_graph: c.graph.is_some(),
                multicam: c.is_multicam(),
            })
            .collect())
    }

    #[frb(sync)]
    pub fn next_timeline_name(&self) -> Result<String, BridgeError> {
        let state = self.state()?;
        let doc = state
            .read()
            .map_err(|_| BridgeError::ReadFailed)?
            .store
            .snapshot();
        Ok(next_name(&doc))
    }

    #[frb(sync)]
    pub fn new_timeline(
        &self,
        name: String,
        settings: Option<BridgeCompSettings>,
    ) -> Result<CompositionReference, BridgeError> {
        let state = self.state()?;
        let state = state.write().map_err(|_| BridgeError::WriteFailed)?;
        let doc = state.store.snapshot();
        let name = if name.trim().is_empty() {
            next_name(&doc)
        } else {
            name
        };
        let (id, mut ops) = Self::new_comp_ops(&doc, name, settings, None)?;
        let comp = ops
            .iter_mut()
            .find_map(|op| match op {
                Op::AddItem { item, .. } => match item.as_mut() {
                    ProjectItem::Composition(c) if c.id == id => Some(c),
                    _ => None,
                },
                _ => None,
            })
            .ok_or(BridgeError::InvalidComp)?;
        let comp = std::sync::Arc::make_mut(comp);
        comp.set_timeline(true);
        comp.follow_content();
        for audio in [false, true] {
            let mut layer = crate::edits::base_layer(
                lumit_core::edits::layers::track_name(
                    comp.layers.iter().map(|l| l.name.as_str()),
                    audio,
                ),
                LayerKind::Sequence {
                    clips: Default::default(),
                },
                comp.duration.0,
                crate::edits::centred_transform(
                    f64::from(comp.width),
                    f64::from(comp.height),
                    comp.width,
                    comp.height,
                ),
            );
            layer.audio_only = audio;
            comp.layers.push(layer);
        }
        state
            .store
            .commit(Op::Batch { ops })
            .map_err(BridgeError::OpError)?;
        Ok(CompositionReference::new(self.id, id))
    }
}

impl CompositionReference {
    #[frb(sync)]
    pub fn show_as_timeline(&self, timeline: bool) -> Result<(), BridgeError> {
        self.commit(Op::SetCompTimeline {
            comp: self.id(),
            timeline,
        })
    }
}

impl CompositionReference {
    #[frb(sync)]
    pub fn duration_info(&self) -> Result<(bool, i64), BridgeError> {
        let c = self.composition()?;
        Ok((c.automatic_duration(), c.content_frames()))
    }

    #[frb(sync)]
    pub fn set_automatic_duration(&self, automatic: bool) -> Result<(), BridgeError> {
        let c = self.composition()?;
        if c.automatic_duration() == automatic {
            return Ok(());
        }
        self.commit(Op::SetAutomaticDuration {
            comp: self.id(),
            fixed: (!automatic).then_some(c.duration),
        })
    }
}
