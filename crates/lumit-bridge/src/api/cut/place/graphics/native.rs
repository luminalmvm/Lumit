use super::*;
use crate::api::assets::BridgeTextDocument;
use crate::api::layer::BridgeShapeItem;

use lumit_core::sequence::ownership::{is_artwork, ARTWORK};

pub(crate) fn artwork_content(comp: &Composition) -> Option<&Layer> {
    is_artwork(comp)
        .then(|| {
            comp.layers.iter().find(|layer| {
                layer.extra.get(ARTWORK).and_then(|value| value.as_bool()) == Some(true)
            })
        })
        .flatten()
}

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
            Self::Rectangle { name } => super::rectangle(comp, &name).0,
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
            let layer = artwork.into_layer(&self.composition()?)?;
            let content = self.add_at(layer, None)?;
            return Ok(BridgeArtworkPlacement {
                row: content.clone(),
                clip: None,
                content,
            });
        };
        let mut settings = self.get_settings()?;
        let mut made = None;
        let result = cut(self, |mut edit| {
            if edit.comp.graph.is_some() {
                return Err(BridgeError::InvalidComp.into());
            }
            let at = edit.time(span.start_frame.max(0))?;
            let end = match span.end_frame {
                Some(frame) => edit.time(frame)?,
                None => {
                    let end = at.checked_add(Rational::new(5, 1)?)?;
                    edit.time(edit.comp.frame_rate.nearest_frame_at(CompTime(end)))?
                }
            };
            let length = end.checked_sub(at)?;
            if length <= Rational::ZERO {
                return Err(BridgeError::InvalidTime.into());
            }
            let doc = self.document()?;
            let row = edit.overlay_row(span.target, at, end)?;
            let duration = edit.comp.duration.0.max(length);
            settings.duration = BridgeRational {
                num: duration.num(),
                den: duration.den(),
            };
            settings.background = [0.0; 4];
            let content = artwork.into_layer(&edit.comp)?;
            let id = content.id;
            let (source, ops) = artwork_source_ops(&doc, settings, content, duration)?;
            let content_ref = LayerReference::new(project, source, id);
            edit.first = ops;
            let clip = Clip::new(ClipSource::Comp(source), Rational::ZERO, length, at, length);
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
        let row = doc
            .comp(self.id())
            .and_then(|c| c.layers.iter().find(|l| l.id == layer))
            .ok_or(BridgeError::InvalidLayer)?;
        let placement = crate::editorial_placement::find(row, clip)?;
        let Some(source) = placement.artwork_source() else {
            return Ok(None);
        };
        Ok(doc.comp(source).and_then(|comp| {
            let layer = artwork_content(comp)?;
            Some(LayerReference::new(self.project_id(), comp.id, layer.id))
        }))
    }

    #[frb(sync)]
    pub fn edit_artwork_layer(
        &self,
        layer: Uuid,
        clip: Uuid,
    ) -> Result<Option<LayerReference>, BridgeError> {
        Ok(self.prepare_artwork_edit(layer, clip)?.map(|e| e.content))
    }

    #[frb(sync)]
    pub fn prepare_artwork_edit(
        &self,
        layer: Uuid,
        clip: Uuid,
    ) -> Result<Option<BridgeArtworkEdit>, BridgeError> {
        let doc = self.document()?;
        let row = doc
            .comp(self.id())
            .and_then(|c| c.layers.iter().find(|l| l.id == layer))
            .ok_or(BridgeError::InvalidLayer)?;
        if row.switches.locked {
            return Err(BridgeError::InvalidLayer);
        }
        let placement = crate::editorial_placement::find(row, clip)?;
        let mut ids = Default::default();
        if let Some(source) = placement.artwork_source() {
            let Some(content) = doc.comp(source).and_then(artwork_content) else {
                return Ok(None);
            };
            if content.switches.locked {
                return Err(BridgeError::InvalidLayer);
            }
            if lumit_core::sequence::ownership::count_uses(&doc, source, true, 2) > 1 {
                if self.copy_placement(clip, Some(&doc), &mut ids)? != BridgeCutResult::Done {
                    return Err(BridgeError::InvalidLayer);
                }
            }
        } else if !super::super::adjustment::add_coverage(self, layer, clip)? {
            return Ok(None);
        }
        Ok(self
            .artwork_layer(layer, clip)?
            .map(|content| BridgeArtworkEdit {
                content,
                ids: ids.into_iter().collect(),
            }))
    }
}

#[frb(non_opaque)]
pub struct BridgeArtworkEdit {
    pub content: LayerReference,
    pub ids: Vec<(Uuid, Uuid)>,
}
