use super::{CompTime, Document, Op, OpError, Uuid};
use crate::model::{Composition, LayerKind, ProjectItem};
use crate::time::Duration;

pub(super) fn set_start(
    doc: &mut Document,
    comp: Uuid,
    start: CompTime,
    trimmed: Option<CompTime>,
) -> Result<Op, OpError> {
    let c = doc.comp_mut(comp).ok_or(OpError::UnknownComp)?;
    let previous = Op::SetCompStart {
        comp,
        start: c.start_timecode(),
        trimmed: trimmed.map(|_| c.trimmed()),
    };
    c.set_start_timecode(start);
    if let Some(trimmed) = trimmed {
        c.set_trimmed(trimmed);
    }
    Ok(previous)
}

impl Composition {
    pub fn automatic_duration(&self) -> bool {
        self.extra
            .get("automatic_duration")
            .and_then(|v| v.as_bool())
            == Some(true)
    }

    pub fn content_frames(&self) -> i64 {
        let end = self
            .layers
            .iter()
            .filter(|l| {
                !l.is_bus()
                    && !l.adjustment
                    && !matches!(
                        l.kind,
                        LayerKind::Adjustment
                            | LayerKind::Camera { .. }
                            | LayerKind::Light { .. }
                            | LayerKind::Null
                    )
            })
            .filter_map(|l| l.occupied_span().map(|(_, end)| end))
            .max();
        let Some(end) = end else { return 0 };
        let frame = self.frame_rate.frame_at(end).max(0);
        if self
            .frame_rate
            .time_of_frame(frame)
            .is_ok_and(|at| at < end)
        {
            frame.saturating_add(1)
        } else {
            frame
        }
    }

    pub fn follow_content(&mut self) {
        self.extra.insert("automatic_duration".into(), true.into());
        self.fit_content();
    }

    fn content_length(&self) -> Option<Duration> {
        let end = self.frame_rate.time_of_frame(self.content_frames().max(1));
        end.ok().map(|end| Duration(end.0))
    }

    pub(super) fn current_length(&self) -> Duration {
        let content = self.automatic_duration().then(|| self.content_length());
        content.flatten().unwrap_or(self.duration)
    }

    fn fit_content(&mut self) {
        if let Some(length) = self.content_length() {
            self.duration = length;
            self.work_area = super::work_area_within(self.work_area, length);
        }
    }
}

pub(super) fn resolve(doc: &mut Document, op: &Op) -> Vec<Op> {
    fn affected(op: &Op, ids: &mut std::collections::BTreeSet<Uuid>) {
        match op {
            Op::Batch { ops } => {
                for member in ops {
                    affected(member, ids);
                }
            }
            Op::AddItem { item, .. } => {
                if let ProjectItem::Composition(c) = item.as_ref() {
                    ids.insert(c.id);
                }
            }
            Op::SetCompSettings { comp, .. }
            | Op::SetAutomaticDuration { comp, .. }
            | Op::AddLayer { comp, .. }
            | Op::RemoveLayer { comp, .. }
            | Op::SetLayerSpan { comp, .. }
            | Op::SetLayerKind { comp, .. }
            | Op::SetLayerAdjustment { comp, .. }
            | Op::SetSequenceClips { comp, .. }
            | Op::SpliceSequence { comp, .. }
            | Op::EditCaptions { comp, .. } => {
                ids.insert(*comp);
            }
            _ => {}
        }
    }
    let mut ids = std::collections::BTreeSet::new();
    affected(op, &mut ids);
    let mut trimmed = Vec::new();
    for id in ids {
        if doc.comp(id).is_some_and(Composition::automatic_duration) {
            if let Some(comp) = doc.comp_mut(id) {
                let work_area = comp.work_area;
                comp.fit_content();
                if comp.work_area != work_area {
                    trimmed.push(Op::SetWorkArea {
                        comp: id,
                        work_area,
                    });
                }
            }
        }
    }
    trimmed
}

pub(super) fn settings(doc: &mut Document, op: &Op) -> Result<Op, OpError> {
    match op {
        Op::SetCompSettings {
            comp,
            name,
            width,
            height,
            frame_rate,
            duration,
            background,
        } => {
            let c = doc.comp_mut(*comp).ok_or(OpError::UnknownComp)?;
            let old_size = (f64::from(c.width), f64::from(c.height));
            let inverse = Op::SetCompSettings {
                comp: *comp,
                name: std::mem::replace(&mut c.name, name.clone()),
                width: std::mem::replace(&mut c.width, *width),
                height: std::mem::replace(&mut c.height, *height),
                frame_rate: std::mem::replace(&mut c.frame_rate, *frame_rate),
                duration: std::mem::replace(&mut c.duration, *duration),
                background: std::mem::replace(&mut c.background, *background),
            };
            let kept = super::work_area_within(c.work_area, *duration);
            let work_area = std::mem::replace(&mut c.work_area, kept);
            crate::sequence::geometry::resize_source(
                doc,
                crate::sequence::ClipSource::Comp(*comp),
                old_size,
                (f64::from(*width), f64::from(*height)),
            );
            if kept == work_area {
                return Ok(inverse);
            }
            Ok(Op::Batch {
                ops: vec![
                    inverse,
                    Op::SetWorkArea {
                        comp: *comp,
                        work_area,
                    },
                ],
            })
        }
        Op::SetAutomaticDuration { comp, fixed } => {
            let c = doc.comp_mut(*comp).ok_or(OpError::UnknownComp)?;
            let previous = (!c.automatic_duration()).then_some(c.duration);
            if let Some(duration) = fixed {
                if duration.0 <= crate::time::Rational::ZERO {
                    return Err(OpError::InvalidSpan);
                }
                c.extra.remove("automatic_duration");
                c.duration = *duration;
            } else {
                c.extra.insert("automatic_duration".into(), true.into());
            }
            Ok(Op::SetAutomaticDuration {
                comp: *comp,
                fixed: previous,
            })
        }
        _ => Err(OpError::UnknownComp),
    }
}
