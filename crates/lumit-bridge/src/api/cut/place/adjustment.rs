use super::super::*;
use super::graphics::native::artwork_source_ops;
use super::graphics::BridgeGraphicPlacement;

pub(in crate::api::cut) fn validate(rows: &[Row]) -> Cut {
    for row in rows {
        if !row
            .clips
            .iter()
            .any(|clip| clip.source == ClipSource::Adjustment)
        {
            continue;
        }
        if row.audio_only {
            return Err(BridgeCutResult::WrongLayer.into());
        }
        let mut clips: Vec<_> = row.clips.iter().collect();
        clips.sort_unstable_by_key(|clip| clip.place_start);
        let mut all_end = Rational::ZERO;
        let mut adjustment_end = Rational::ZERO;
        for clip in clips {
            let adjustment = clip.source == ClipSource::Adjustment;
            let previous_end = if adjustment { all_end } else { adjustment_end };
            if clip.place_start < previous_end {
                return Err(BridgeCutResult::Overlap.into());
            }
            let end = clip.place_end();
            all_end = all_end.max(end);
            if adjustment {
                adjustment_end = end;
            }
        }
    }
    Ok(())
}

fn coverage_ops(
    doc: &lumit_core::model::Document,
    comp: &Composition,
    mut settings: BridgeCompSettings,
    length: Rational,
) -> Result<(Uuid, Vec<Op>), BridgeError> {
    let duration = comp.duration.0.max(length);
    settings.duration = BridgeRational {
        num: duration.num(),
        den: duration.den(),
    };
    settings.background = [0.0; 4];
    artwork_source_ops(
        doc,
        settings,
        crate::edits::adjustment_layer(comp),
        duration,
    )
}

impl Edit<'_> {
    pub(in crate::api::cut) fn add_coverage(&mut self, owner: Uuid, clip: Uuid) -> Cut {
        let settings = BridgeCompSettings::read(&self.comp);
        let (r, c) = self.find(clip)?;
        if self.rows[r].id != owner || self.rows[r].locked {
            return Err(BridgeCutResult::Locked.into());
        }
        let placement = &mut self.rows[r].clips[c];
        if placement.source != ClipSource::Adjustment || placement.adjustment_coverage.is_some() {
            return Err(BridgeCutResult::Nothing.into());
        }
        let doc = self.base.as_deref().ok_or(BridgeError::InvalidComp)?;
        let (source, ops) = coverage_ops(doc, &self.comp, settings, placement.source_out)?;
        placement.adjustment_coverage = Some(source);
        self.first = ops;
        Ok(())
    }
}

impl CompositionReference {
    #[frb(sync)]
    pub fn cut_insert_adjustment(
        &self,
        target: Option<Uuid>,
        start_frame: i64,
        end_frame: Option<i64>,
    ) -> Result<BridgeGraphicPlacement, BridgeError> {
        let mut made = None;
        let result = cut(self, |mut edit| {
            if edit.comp.graph.is_some() {
                return Err(BridgeError::InvalidComp.into());
            }
            let at = edit.time(start_frame.max(0))?;
            let end = match end_frame {
                Some(frame) => edit.time(frame)?,
                None => edit.time(
                    edit.comp
                        .frame_rate
                        .nearest_frame_at(CompTime(at.checked_add(Rational::new(5, 1)?)?)),
                )?,
            };
            let length = end.checked_sub(at)?;
            if length <= Rational::ZERO {
                return Err(BridgeError::InvalidTime.into());
            }
            let row = edit.overlay_row(target, at, end)?;
            let mut clip = Clip::new(ClipSource::Adjustment, Rational::ZERO, length, at, length);
            clip.audible = false;
            let doc = edit.base.as_deref().ok_or(BridgeError::InvalidComp)?;
            let settings = BridgeCompSettings::read(&edit.comp);
            let (source, ops) = coverage_ops(doc, &edit.comp, settings, length)?;
            clip.adjustment_coverage = Some(source);
            edit.first = ops;
            made = Some(BridgeGraphicPlacement {
                layer: LayerReference::new(self.project_id(), self.id(), edit.rows[row].id),
                clip: clip.id,
            });
            edit.rows[row].clips.push(clip);
            edit.commit()
        })?;
        made.filter(|_| result == BridgeCutResult::Done)
            .ok_or(BridgeError::InvalidLayer)
    }
}
