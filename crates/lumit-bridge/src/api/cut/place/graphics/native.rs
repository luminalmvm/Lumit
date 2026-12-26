use super::super::timeline::{nested, PlacementClock};
use super::*;
use crate::api::assets::BridgeTextDocument;
use crate::api::composition::BridgeLayerEntry;
use crate::api::layer::property_edit::PropertyEdit;
use crate::api::layer::BridgeShapeItem;
use lumit_core::model::Document;
use lumit_core::sequence::ownership::count_uses;

use lumit_core::sequence::ownership::{artwork_layer, ARTWORK};

pub(in crate::api::cut) fn artwork_source_ops(
    doc: &lumit_core::model::Document,
    settings: BridgeCompSettings,
    mut content: Layer,
    duration: Rational,
) -> Result<(Uuid, Vec<Op>), BridgeError> {
    let (source, mut ops) =
        ProjectReference::new_comp_ops(doc, content.name.clone(), Some(settings), None)?;
    let comp = ops
        .iter_mut()
        .find_map(|op| match op {
            Op::AddItem { item, .. } => match item.as_mut() {
                ProjectItem::Composition(comp) if comp.id == source => Some(comp),
                _ => None,
            },
            _ => None,
        })
        .ok_or(BridgeError::InvalidComp)?;
    content.out_point = CompTime(duration);
    content.extra.insert(ARTWORK.into(), true.into());
    let comp = std::sync::Arc::make_mut(comp);
    comp.layers.push(content);
    comp.extra.insert(ARTWORK.into(), true.into());
    Ok((source, ops))
}

#[frb(non_opaque)]
pub enum BridgeArtwork {
    Title {
        name: String,
    },
    Rectangle {
        name: String,
    },
    Text {
        document: BridgeTextDocument,
        x: f64,
        y: f64,
    },
    Shape {
        name: String,
        contents: Vec<BridgeShapeItem>,
    },
}

#[frb(non_opaque)]
pub struct BridgeArtworkSpan {
    pub target: Option<Uuid>,
    pub start_frame: i64,
    pub end_frame: Option<i64>,
}

#[frb(non_opaque)]
pub struct BridgeArtworkPlacement {
    pub row: LayerReference,
    pub clip: Option<Uuid>,
    pub content: LayerReference,
}

impl BridgeArtwork {
    fn into_layer(self, comp: &Composition) -> Result<Layer, BridgeError> {
        Ok(match self {
            Self::Title { name } => crate::api::composition::text::starter(comp, name),
            Self::Rectangle { name } => super::rectangle(comp, &name),
            Self::Text { document, x, y } => {
                crate::api::composition::text::at(comp, document, x, y)?
            }
            Self::Shape { name, contents } => {
                crate::api::composition::shape_artwork::layer(comp, name, &contents)?
            }
        })
    }
}

impl CompositionReference {
    #[frb(sync)]
    pub fn create_artwork(
        &self,
        artwork: BridgeArtwork,
        span: Option<BridgeArtworkSpan>,
    ) -> Result<BridgeArtworkPlacement, BridgeError> {
        let project = self.project_id();
        let Some(span) = span else {
            let layer = artwork.into_layer(&*self.composition()?)?;
            let content = self.add_at(layer, None)?;
            return Ok(BridgeArtworkPlacement {
                row: content.clone(),
                clip: None,
                content,
            });
        };
        let mut made = None;
        let result = cut(self, |mut edit| {
            let (at, end) = edit.artwork_span(&span, None)?;
            let (row, at, end) = edit.overlay_row(span.target, at, end)?;
            let length = end.checked_sub(at)?;
            let mut settings = BridgeCompSettings::read(&edit.comp);
            let duration = edit.comp.duration.0.max(length);
            settings.duration = BridgeRational {
                num: duration.num(),
                den: duration.den(),
            };
            settings.background = [0.0; 4];
            let doc = edit.base.as_ref().ok_or(BridgeError::InvalidComp)?;
            let mut content = artwork.into_layer(&edit.comp)?;
            if let LayerKind::Text { document } = &mut content.kind {
                if let Some(style) = edit
                    .comp
                    .layers
                    .iter()
                    .find(|l| l.id == edit.rows[row].id)
                    .and_then(|l| lumit_core::captions::titles::template(doc, l))
                {
                    crate::captioning::titles_edit::apply(document, &style);
                }
            }
            let id = content.id;
            let (source, ops) = artwork_source_ops(doc, settings, content, duration)?;
            let content_ref = LayerReference::new(project, source, id);
            edit.first = ops;
            let mut clip = Clip::new(ClipSource::Comp(source), Rational::ZERO, length, at, length);
            clip.audible = false;
            made = Some(BridgeArtworkPlacement {
                row: LayerReference::new(project, edit.comp.id, edit.rows[row].id),
                content: content_ref,
                clip: Some(clip.id),
            });
            edit.rows[row].clips.push(clip);
            edit.commit()
        })?;
        made.filter(|_| result == BridgeCutResult::Done)
            .ok_or(BridgeError::InvalidLayer)
    }

    #[frb(sync)]
    pub fn artwork_layer(
        &self,
        layer: Uuid,
        clip: Uuid,
    ) -> Result<Option<LayerReference>, BridgeError> {
        let doc = self.document()?;
        Ok(self
            .artwork_in(&doc, layer, clip)?
            .map(|(comp, content)| LayerReference::new(self.project_id(), comp.id, content.id)))
    }

    #[frb(ignore)]
    fn artwork_in<'a>(
        &self,
        doc: &'a Document,
        layer: Uuid,
        clip: Uuid,
    ) -> Result<Option<(&'a Composition, &'a Layer)>, BridgeError> {
        let row = doc
            .comp(self.id())
            .and_then(|c| c.layers.iter().find(|l| l.id == layer))
            .ok_or(BridgeError::InvalidLayer)?;
        let placement = crate::editorial_placement::find(row, clip)?;
        Ok(placement
            .artwork_source()
            .and_then(|source| doc.comp(source))
            .and_then(|c| Some((c, artwork_layer(c)?))))
    }

    #[frb(sync)]
    pub fn read_artwork(
        &self,
        layer: Uuid,
        clip: Uuid,
        revision: Option<u64>,
    ) -> Result<Option<BridgeArtworkRead>, BridgeError> {
        let state = self.project()?;
        let state = state.read().map_err(|_| BridgeError::ReadFailed)?;
        let (doc, at) = state.store.snapshot_and_revision();
        let mut sources = crate::editorial_placement::sources::Sources::new(state.path.clone());
        drop(state);
        if revision.is_some_and(|r| r != at) {
            return Ok(None);
        }
        let (comp, clock) = match nested(&doc, self.id(), layer, clip) {
            Err(BridgeError::InvalidComp) => return Ok(None),
            other => other?,
        };
        let Some(content) = artwork_layer(comp) else {
            return Ok(None);
        };
        let info = crate::api::layer::read::info(
            self.project_id(),
            &mut sources,
            &doc,
            comp,
            content,
            None,
            None,
        );
        Ok(Some(BridgeArtworkRead {
            entry: BridgeLayerEntry {
                layer: LayerReference::new(self.project_id(), comp.id, content.id),
                info,
                cut_info: None,
            },
            source: BridgeCompSettings::read(comp),
            shared: count_uses(&doc, comp.id, true, 2) > 1,
            revision: at,
            clock,
        }))
    }

    #[frb(sync)]
    pub fn edit_artwork_layer(
        &self,
        layer: Uuid,
        clip: Uuid,
    ) -> Result<Option<LayerReference>, BridgeError> {
        let change = ProjectReference::new(self.project_id()).begin_property_edit(None)?;
        let result = change.artwork(self, layer, clip, None, true)?;
        change.finish()?;
        Ok(result.map(|e| e.content))
    }
}

#[frb(non_opaque)]
pub struct BridgeArtworkRead {
    pub entry: BridgeLayerEntry,
    pub source: BridgeCompSettings,
    pub shared: bool,
    pub revision: u64,
    pub clock: PlacementClock,
}

impl PropertyEdit {
    #[frb(sync)]
    pub fn stage_artwork(
        &self,
        host: &CompositionReference,
        layer: Uuid,
        clip: Uuid,
        expected: &LayerReference,
    ) -> Result<BridgeArtworkEdit, BridgeError> {
        self.artwork(host, layer, clip, Some(expected), false)
            .and_then(|result| result.ok_or(BridgeError::StaleEdit))
            .inspect_err(|_| self.cancel())
    }

    #[frb(ignore)]
    fn artwork(
        &self,
        host: &CompositionReference,
        layer: Uuid,
        clip: Uuid,
        expected: Option<&LayerReference>,
        explicit: bool,
    ) -> Result<Option<BridgeArtworkEdit>, BridgeError> {
        let project = host.project_id();
        let doc = self.snapshot(project)?;
        let row = doc
            .comp(host.id())
            .and_then(|c| c.layers.iter().find(|l| l.id == layer))
            .ok_or(BridgeError::InvalidLayer)?;
        if row.switches.locked {
            return Err(BridgeError::OpError(lumit_core::ops::OpError::LayerLocked));
        }
        let key = expected
            .filter(|old| old.project_id() == project)
            .map(|old| crate::api::layer::property_edit::ArtworkKey {
                host: host.id(),
                layer,
                clip,
                source: old.comp_id(),
                content: old.id(),
            });
        let selected = host.artwork_in(&doc, layer, clip)?;
        if let Some(key) = key {
            if let Some(copy) = self.artwork_copy(key, None)? {
                if selected.is_some_and(|(c, l)| {
                    copy.content.comp_id() == c.id
                        && copy.content.id() == l.id
                        && !l.switches.locked
                }) {
                    return Ok(Some(copy));
                }
                return Err(BridgeError::StaleEdit);
            }
        }
        if let Some((comp, content)) = selected {
            if expected.is_some_and(|old| {
                old.project_id() != project || old.comp_id() != comp.id || old.id() != content.id
            }) {
                return Err(BridgeError::StaleEdit);
            }
            if content.switches.locked {
                return Err(BridgeError::OpError(lumit_core::ops::OpError::LayerLocked));
            }
            if count_uses(&doc, comp.id, true, 2) <= 1 {
                return Ok(Some(BridgeArtworkEdit {
                    content: LayerReference::new(project, comp.id, content.id),
                    ids: Vec::new(),
                }));
            }
        } else if expected.is_some() {
            return Err(BridgeError::StaleEdit);
        }
        let plan = Edit::over(host, doc.clone(), 0).and_then(|mut edit| {
            let ids = if selected.is_some() {
                edit.copy_placement(clip)?.ids
            } else {
                edit.add_coverage(layer, clip)?;
                Default::default()
            };
            Ok((ids, edit.batch(&doc)?))
        });
        let (ids, op) = match plan {
            Ok((ids, Some(op))) => (ids, op),
            Ok((_, None)) | Err(Stop::Refused(BridgeCutResult::Nothing)) => return Ok(None),
            Err(Stop::Refused(BridgeCutResult::Locked) | Stop::Locked(_)) => {
                return Err(BridgeError::OpError(lumit_core::ops::OpError::LayerLocked))
            }
            Err(Stop::Refused(_)) => return Err(BridgeError::InvalidLayer),
            Err(Stop::Failed(error)) => return Err(error),
        };
        self.stage(project, Some(&doc), op, explicit)?;
        let after = self.snapshot(project)?;
        let (source, content) = host
            .artwork_in(&after, layer, clip)?
            .ok_or(BridgeError::InvalidLayer)?;
        let copy = BridgeArtworkEdit {
            content: LayerReference::new(project, source.id, content.id),
            ids,
        };
        if let Some(key) = key {
            self.artwork_copy(key, Some(copy.clone()))?;
        }
        Ok(Some(copy))
    }
}

#[frb(non_opaque)]
#[derive(Clone)]
pub struct BridgeArtworkEdit {
    pub content: LayerReference,
    pub ids: Vec<(Uuid, Uuid)>,
}
