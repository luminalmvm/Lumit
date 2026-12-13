use super::*;
use crate::api::assets::BridgeTextDocument;
use crate::api::layer::BridgeShapeItem;

const ARTWORK: &str = "placement_artwork";

pub(crate) fn is_artwork(comp: &Composition) -> bool {
    comp.extra.get(ARTWORK).and_then(|value| value.as_bool()) == Some(true)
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
            let (source, ops) =
                ProjectReference::new_comp_ops(&doc, content.name.clone(), Some(settings), None)?;
            let mut source_comp = ops
                .into_iter()
                .find_map(|op| match op {
                    Op::AddItem { item, .. } => match *item {
                        ProjectItem::Composition(comp) if comp.id == source => Some(comp),
                        _ => None,
                    },
                    _ => None,
                })
                .ok_or(BridgeError::InvalidComp)?;
            let mut content = content;
            content.out_point = CompTime(duration);
            content.extra.insert(ARTWORK.into(), true.into());
            let content_ref = LayerReference::new(project, source, content.id);
            source_comp.layers.push(content);
            source_comp.extra.insert(ARTWORK.into(), true.into());
            edit.first = vec![Op::AddItem {
                index: doc.items.len(),
                item: Box::new(ProjectItem::Composition(source_comp)),
            }];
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
        let ClipSource::Comp(source) = placement.source else {
            return Ok(None);
        };
        Ok(doc.comp(source).filter(|c| is_artwork(c)).and_then(|comp| {
            let layer = comp.layers.iter().find(|layer| {
                layer.extra.get(ARTWORK).and_then(|value| value.as_bool()) == Some(true)
            })?;
            Some(LayerReference::new(self.project_id(), comp.id, layer.id))
        }))
    }

    #[frb(sync)]
    pub fn edit_artwork_layer(
        &self,
        layer: Uuid,
        clip: Uuid,
    ) -> Result<Option<LayerReference>, BridgeError> {
        let Some(content) = self.artwork_layer(layer, clip)? else {
            return Ok(None);
        };
        let doc = self.document()?;
        let row = doc
            .comp(self.id())
            .and_then(|c| c.layers.iter().find(|l| l.id == layer))
            .ok_or(BridgeError::InvalidLayer)?;
        if row.switches.locked {
            return Err(BridgeError::InvalidLayer);
        }
        let source = CompositionReference::new(self.project_id(), content.comp_id);
        if source.composition_use_count()? > 1 {
            if self.cut_make_independent(clip)? != BridgeCutResult::Done {
                return Err(BridgeError::InvalidLayer);
            }
            return self.artwork_layer(layer, clip);
        }
        Ok(Some(content))
    }
}
