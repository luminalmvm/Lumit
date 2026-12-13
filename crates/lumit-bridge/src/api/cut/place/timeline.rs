use super::super::*;
use lumit_core::model::Document;

impl CompositionReference {
    #[frb(sync)]
    pub fn cut_move_to_new_sound_layer(
        &self,
        clip: Uuid,
        by_frames: i64,
        linked: bool,
        how: BridgeCutMove,
    ) -> Result<BridgeCutResult, BridgeError> {
        cut(self, |mut edit| {
            let (r, _) = edit.find(clip)?;
            if !edit.rows[r].audio_only {
                return Err(BridgeCutResult::WrongLayer.into());
            }
            let row = edit.add_row(
                None,
                true,
                f64::from(edit.comp.width),
                f64::from(edit.comp.height),
            );
            let target = LayerReference::new(self.project_id(), edit.comp.id, edit.rows[row].id);
            edit.move_by(&[], clip, by_frames, Some(target), linked, false, how)?;
            edit.commit()
        })
    }

    #[frb(sync)]
    pub fn cut_timeline_from_source(
        &self,
        name: String,
    ) -> Result<CompositionReference, BridgeError> {
        let doc = self.document()?;
        let source = doc.comp(self.id()).ok_or(BridgeError::InvalidComp)?;
        let (id, mut ops) =
            ProjectReference::new_comp_ops(&doc, name, Some(self.get_settings()?), None)?;
        let mut clip = Clip::new(
            ClipSource::Comp(source.id),
            Rational::ZERO,
            source.duration.0,
            Rational::ZERO,
            source.duration.0,
        );
        clip.audible = false;
        for op in &mut ops {
            if let Op::AddItem { item, .. } = op {
                if let ProjectItem::Composition(timeline) = item.as_mut() {
                    let timeline = std::sync::Arc::make_mut(timeline);
                    timeline.set_timeline(true);
                    timeline.set_start_timecode(source.start_timecode());
                    let mut layer = crate::edits::precomp_layer(&doc, timeline, source);
                    layer.name = lumit_core::edits::layers::track_name(std::iter::empty(), false);
                    let (mut picture, sound) = crate::editorial_placement::separate_precomp_sound(
                        &doc,
                        layer,
                        lumit_core::edits::layers::track_name(std::iter::empty(), true),
                    )?;
                    if sound.is_none() {
                        picture.kind = LayerKind::Sequence {
                            clips: vec![clip].into(),
                        };
                    }
                    timeline.layers.push(picture);
                    timeline.layers.extend(sound);
                    break;
                }
            }
        }
        self.commit(Op::Batch { ops })?;
        Ok(CompositionReference::new(self.project_id(), id))
    }

    #[frb(sync)]
    pub fn cut_nested_frame(
        &self,
        layer: Uuid,
        clip: Uuid,
        frame: i64,
    ) -> Result<i64, BridgeError> {
        nested(self.document()?.as_ref(), self.id(), layer, clip)?
            .1
            .source_frame(frame)
    }
}

#[frb(opaque)]
pub struct PlacementClock {
    clock: lumit_core::sequence::nested::NestedClock,
}

impl PlacementClock {
    #[frb(sync)]
    pub fn source_frame(&self, frame: i64) -> Result<i64, BridgeError> {
        self.clock
            .source_frame(frame)
            .ok_or(BridgeError::InvalidTime)
    }

    #[frb(sync)]
    pub fn programme_frame(&self, frame: i64, focus: i64) -> Option<i64> {
        self.clock.programme_frame(frame, focus)
    }

    pub fn expression_frame(
        &self,
        frame: i64,
        focus: i64,
        offset: u64,
    ) -> Result<(Option<i64>, Option<u64>), BridgeError> {
        let (found, done) = self
            .clock
            .expression_window(frame, focus, offset, 128)
            .ok_or(BridgeError::InvalidTime)?;
        Ok((found, if done { None } else { offset.checked_add(128) }))
    }
}

pub(crate) fn nested(
    doc: &Document,
    host: Uuid,
    layer: Uuid,
    clip: Uuid,
) -> Result<(&Composition, PlacementClock), BridgeError> {
    let host = doc.comp(host).ok_or(BridgeError::InvalidComp)?;
    let row = host
        .layers
        .iter()
        .find(|l| l.id == layer)
        .ok_or(BridgeError::InvalidLayer)?;
    let clip = crate::editorial_placement::find(row, clip)?;
    let inner = clip
        .artwork_source()
        .and_then(|id| doc.comp(id))
        .ok_or(BridgeError::InvalidComp)?;
    let clock = lumit_core::sequence::nested::NestedClock::new(host, row, &clip, inner)
        .ok_or(BridgeError::InvalidTime)?;
    Ok((inner, PlacementClock { clock }))
}

impl Edit<'_> {
    pub(in crate::api::cut) fn copy_placement(
        &mut self,
        clip: Uuid,
    ) -> Cut<sequence::ownership::CopyMap> {
        let (r, c) = self.find(clip)?;
        let selected = &self.rows[r].clips[c];
        let source = selected
            .artwork_source()
            .ok_or(BridgeCutResult::WrongLayer)?;
        let mut members = Vec::new();
        for (row_index, row) in self.rows.iter().enumerate() {
            for (index, member) in row.clips.iter().enumerate() {
                if !selected.shares_placement(member) {
                    continue;
                }
                if row.locked {
                    return Err(Stop::Locked(row.id));
                }
                if member.angle.is_some() {
                    return Err(BridgeCutResult::WrongLayer.into());
                }
                members.push((row_index, index));
            }
        }
        let doc = self.base.as_deref().ok_or(BridgeError::InvalidComp)?;
        let (copy, ops, ids) = crate::api::composition::duplicate::with_ids(doc, source, false)?;

        let graph = ops.iter().find_map(|op| match op {
            Op::AddItem { item, .. } => match item.as_ref() {
                ProjectItem::Composition(c) if c.id == copy => c.graph.as_ref(),
                _ => None,
            },
            _ => None,
        });
        for (row, index) in members {
            let placement = &mut self.rows[row].clips[index];
            match placement.source {
                ClipSource::Adjustment => placement.adjustment_coverage = Some(copy),
                _ => placement.source = ClipSource::Comp(copy),
            }
            if let Some(inputs) = &mut placement.inputs {
                lumit_core::fx::effects::template::rebind(inputs, copy);
                if let Some(graph) = graph.filter(|_| {
                    lumit_core::fx::effects::node_graph::comp_of(inputs) == Some(source)
                }) {
                    lumit_core::fx::effects::node_graph::bind(inputs, copy, graph);
                }
            }
        }
        self.first = ops;
        let mut ids: Vec<_> = ids.into_iter().collect();
        ids.sort_unstable();
        Ok(sequence::ownership::CopyMap { source, copy, ids })
    }
}
