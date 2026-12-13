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
            edit.move_by(&[], clip, by_frames, Some(target), linked, false, how)?
                .commit()
        })
    }

    #[frb(sync)]
    pub fn cut_make_independent(&self, clip: Uuid) -> Result<BridgeCutResult, BridgeError> {
        self.copy_placement(clip, None, &mut Default::default())
    }

    #[frb(ignore)]
    pub(crate) fn copy_placement(
        &self,
        clip: Uuid,
        base: Option<&std::sync::Arc<Document>>,
        remap: &mut lumit_core::edits::identity::Remap,
    ) -> Result<BridgeCutResult, BridgeError> {
        cut(self, |mut edit| {
            if let Some(expected) = base {
                if !edit
                    .base
                    .as_ref()
                    .is_some_and(|doc| std::sync::Arc::ptr_eq(doc, expected))
                {
                    return Err(BridgeCutResult::Stale.into());
                }
            }
            let (r, c) = edit.find(clip)?;
            let selected = &edit.rows[r].clips[c];
            let source = selected
                .artwork_source()
                .ok_or(BridgeCutResult::WrongLayer)?;
            let mut members = Vec::new();
            for (row_index, row) in edit.rows.iter().enumerate() {
                for (index, member) in row.clips.iter().enumerate() {
                    if !selected.shares_placement(member) {
                        continue;
                    }
                    if row.locked {
                        return Err(BridgeCutResult::Locked.into());
                    }
                    if member.angle.is_some() {
                        return Err(BridgeCutResult::WrongLayer.into());
                    }
                    members.push((row_index, index));
                }
            }
            let doc = edit.base.as_deref().ok_or(BridgeError::InvalidComp)?;
            let (copy, ops, ids) =
                crate::api::composition::duplicate::with_ids(doc, source, false)?;
            *remap = ids;
            let graph = ops.iter().find_map(|op| match op {
                Op::AddItem { item, .. } => match item.as_ref() {
                    ProjectItem::Composition(c) if c.id == copy => c.graph.as_ref(),
                    _ => None,
                },
                _ => None,
            });
            for (row, index) in members {
                let placement = &mut edit.rows[row].clips[index];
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
            edit.first = ops;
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
                    timeline.set_timeline(true);
                    timeline.set_start_timecode(source.start_timecode());
                    let mut layer = crate::edits::precomp_layer(&doc, timeline, source);
                    layer.name = super::track_name(std::iter::empty(), false);
                    let (mut picture, sound) = crate::editorial_placement::separate_precomp_sound(
                        &doc,
                        layer,
                        super::track_name(std::iter::empty(), true),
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
        nested_frame(self.document()?.as_ref(), self.id(), layer, clip, frame)
    }
}

fn nested_frame(
    doc: &Document,
    host: Uuid,
    layer: Uuid,
    clip: Uuid,
    frame: i64,
) -> Result<i64, BridgeError> {
    let host = doc.comp(host).ok_or(BridgeError::InvalidComp)?;
    let row = host
        .layers
        .iter()
        .find(|l| l.id == layer)
        .ok_or(BridgeError::InvalidLayer)?;
    let clip = crate::editorial_placement::find(row, clip)?;
    let Some(id) = clip.artwork_source() else {
        return Err(BridgeError::InvalidComp);
    };
    let inner = doc.comp(id).ok_or(BridgeError::InvalidComp)?;
    let at = host
        .frame_rate
        .time_of_frame(frame)
        .and_then(|at| at.0.checked_sub(row.start_offset.0))
        .map_err(|_| BridgeError::InvalidTime)?;
    let at = if at >= clip.place_start && at < clip.place_end() {
        at
    } else {
        clip.place_start
    };
    let source = if inner.template_timing().is_some() && clip.retime.is_none() {
        Rational::from_f64_on_grid(clip.nested_time(inner, at.to_f64()), Rational::FLICK_DEN)
            .map_err(|_| BridgeError::InvalidTime)?
    } else {
        clip.source_at(at).ok_or(BridgeError::InvalidTime)?
    };
    let rate = inner.frame_rate;
    let full = rate.frame_at(CompTime(inner.duration.0));
    let end = rate
        .time_of_frame(full)
        .map_err(|_| BridgeError::InvalidTime)?;
    let last = if end.0 < inner.duration.0 {
        full
    } else {
        full.saturating_sub(1)
    };
    Ok(rate.frame_at(CompTime(source)).clamp(0, last.max(0)))
}
