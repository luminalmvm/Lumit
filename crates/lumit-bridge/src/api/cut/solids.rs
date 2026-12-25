//! A solid from the Project panel put down in the Cut workspace.

use super::place::graphics::BridgeGraphicPlacement;
use super::*;
use crate::api::assets::{linear_of, BridgeSolidDef};
use lumit_core::sequence::geometry::{PicturePlacement, Sizing};

/// How long a solid is when it is put down, in seconds, as long as a still.
const SOLID_SECONDS: i64 = 5;

impl Edit<'_> {
    /// Put solid `solid` down at `at_frame` as one clip, on `target` or a new
    /// picture Sequence layer at the top the solid's size.
    pub(super) fn place_solid(
        mut self,
        target: Option<LayerReference>,
        solid: Uuid,
        at_frame: i64,
    ) -> Cut {
        let (width, height) = {
            let doc = self.of.document()?;
            let sd = doc.solid(solid).ok_or(BridgeError::InvalidItem)?;
            (f64::from(sd.width), f64::from(sd.height))
        };
        let at = self.time_on(target.as_ref().map(LayerReference::id), at_frame.max(0))?;
        let r = match target {
            Some(layer) => self.row_of(layer.id()).ok_or(BridgeError::NotSequence)?,
            None => self.add_row(None, false, self.comp.width.into(), self.comp.height.into()),
        };
        if self.rows[r].audio_only {
            return Err(BridgeCutResult::WrongLayer.into());
        }
        if self.rows[r].locked {
            return Err(BridgeCutResult::Locked.into());
        }
        let length = Rational::new(SOLID_SECONDS, 1).map_err(|_| BridgeError::InvalidTime)?;
        let mut clip = Clip::new(ClipSource::Solid(solid), Rational::ZERO, length, at, length);
        let canvas = (self.comp.width.into(), self.comp.height.into());
        if canvas != (width, height) {
            clip.placement = Some(Box::new(PicturePlacement::new(
                (width, height),
                canvas,
                Sizing::Original,
            )));
        }
        let dropped = clip.id;
        let row = &mut self.rows[r];
        row.clips.push(clip);
        row.clips = self.divisions.overwrite(&row.clips, dropped).into();
        self.commit()
    }
}

impl CompositionReference {
    #[frb(sync)]
    pub fn cut_insert_solid(
        &self,
        definition: BridgeSolidDef,
        target: Option<Uuid>,
        start_frame: i64,
        end_frame: Option<i64>,
    ) -> Result<BridgeGraphicPlacement, BridgeError> {
        let mut placement = None;
        let result = cut(self, |mut edit| {
            if edit.comp.graph.is_some() {
                return Err(BridgeError::InvalidComp.into());
            }
            let at = edit.time(start_frame.max(0))?;
            let end = match end_frame {
                Some(frame) => edit.time(frame)?,
                None => edit.time(edit.comp.frame_rate.nearest_frame_at(CompTime(
                    at.checked_add(Rational::new(SOLID_SECONDS, 1)?)?,
                )))?,
            };
            let length = end.checked_sub(at)?;
            if length <= Rational::ZERO {
                return Err(BridgeError::InvalidTime.into());
            }
            let (width, height) = (definition.width.max(1), definition.height.max(1));
            let doc = self.document()?;
            let (source, _, mut ops) = crate::edits::white_solid_ops(&doc, width, height);
            for op in &mut ops {
                if let Op::AddItem { item, .. } = op {
                    if let ProjectItem::Solid(solid) = item.as_mut() {
                        solid.colour = linear_of(definition.colour);
                        if !definition.name.trim().is_empty() {
                            solid.name = definition.name.clone();
                        }
                    }
                }
            }
            let row =
                edit.overlay_row_for_size(target, at, end, edit.comp.width, edit.comp.height)?;
            let mut clip = Clip::new(
                ClipSource::Solid(source),
                Rational::ZERO,
                length,
                at,
                length,
            );
            let canvas = (edit.comp.width.into(), edit.comp.height.into());
            let size = (width.into(), height.into());
            if size != canvas {
                clip.placement = Some(Box::new(PicturePlacement::new(
                    size,
                    canvas,
                    Sizing::Original,
                )));
            }
            placement = Some(BridgeGraphicPlacement {
                layer: LayerReference::new(self.project_id(), self.id(), edit.rows[row].id),
                clip: clip.id,
            });
            edit.rows[row].clips.push(clip);
            edit.first = ops;
            edit.commit()
        })?;
        placement
            .filter(|_| result == BridgeCutResult::Done)
            .ok_or(BridgeError::InvalidLayer)
    }
}
