use super::Clip;
use crate::group::{order::GroupOrder, GroupPosition};
use crate::model::{Composition, Layer, LayerKind};
use crate::ops::{Op, OpError};
use crate::time::{CompTime, Rational, TimeError};
use uuid::Uuid;

pub mod cues;
pub mod ripple;
pub mod streams;

pub struct Row {
    pub id: Uuid,
    pub audio_only: bool,
    pub locked: bool,
    pub exclude_from_ripple: bool,
    pub audible: bool,
    pub offset: Rational,
    pub clips: super::list::Clips,
    pub fresh: Option<Layer>,
    pub at: usize,
    pub under: Option<Uuid>,
}

impl Row {
    pub fn of(layer: &Layer) -> Result<Option<Row>, TimeError> {
        let LayerKind::Sequence { clips } = &layer.kind else {
            return Ok(None);
        };
        let offset = layer.start_offset.0;
        let mut clips = clips.clone();
        if !offset.is_zero() {
            for c in &mut clips {
                c.place_start = c.place_start.checked_add(offset)?;
            }
        }
        Ok(Some(Row {
            id: layer.id,
            audio_only: layer.audio_only,
            locked: layer.switches.locked,
            exclude_from_ripple: layer.switches.exclude_from_ripple,
            audible: layer.switches.audible,
            offset,
            clips,
            fresh: None,
            at: 0,
            under: None,
        }))
    }

    pub fn ripples(&self) -> bool {
        !self.locked && !self.exclude_from_ripple
    }
}

#[derive(Debug)]
pub enum EditError {
    Time(TimeError),
    MissingLayer,
    NotSequence,
    Locked(Uuid),
    Empty,
    Stale,
}

impl From<TimeError> for EditError {
    fn from(error: TimeError) -> Self {
        Self::Time(error)
    }
}

impl Layer {
    pub fn occupied_span(&self) -> Option<(CompTime, CompTime)> {
        let LayerKind::Sequence { clips } = &self.kind else {
            return Some((self.in_point, self.out_point));
        };
        let (start, end) = clips.span()?;
        let start = self
            .start_offset
            .0
            .checked_add(start)
            .ok()?
            .max(self.in_point.0);
        let end = self
            .start_offset
            .0
            .checked_add(end)
            .ok()?
            .min(self.out_point.0);
        (start < end).then_some((CompTime(start), CompTime(end)))
    }

    pub fn occupies_time(&self, time: f64) -> bool {
        self.occupied_span()
            .is_some_and(|(start, end)| time >= start.0.to_f64() && time < end.0.to_f64())
    }
}

pub fn row_ops(
    composition: &Composition,
    layer: &Layer,
    clips: Vec<Clip>,
    start_offset: CompTime,
) -> Result<Vec<Op>, EditError> {
    let comp = composition.id;
    let was = (layer.in_point.0, layer.out_point.0, layer.start_offset);
    let span = super::clips_span(&clips);
    let mut ops = Vec::new();
    let mut held = None;
    if let LayerKind::Sequence { clips: old } = &layer.kind {
        held = super::clips_span(old);
        if let Some(edit) = crate::ops::sequence::Splice::between(old, clips) {
            ops.push(Op::SpliceSequence {
                comp,
                layer: layer.id,
                edit,
            });
        }
    } else {
        if super::placement::from_layer(layer)?.is_none() {
            return Err(EditError::NotSequence);
        }
        if layer.audio_streams != Default::default() {
            ops.push(Op::SetLayerAudioStreams {
                comp,
                layer: layer.id,
                streams: Default::default(),
            });
        }
        if layer.retime.is_some() {
            ops.push(Op::SetRetimeProperty {
                comp,
                layer: layer.id,
                retime: None,
            });
        }
        if layer.graph_inputs.is_some() {
            ops.push(Op::SetLayerGraphInputs {
                comp,
                layer: layer.id,
                inputs: None,
            });
        }
        ops.push(Op::SetLayerKind {
            comp,
            layer: layer.id,
            kind: Box::new(LayerKind::Sequence {
                clips: clips.into(),
            }),
        });
    }
    let (start, end) = match span {
        Some((start, end)) => {
            let now = (
                start_offset.0.checked_add(start)?,
                start_offset.0.checked_add(end)?,
            );
            held.and_then(|(start, end)| {
                let zero = was.2 .0;
                let unmoved = (
                    zero.checked_add(start).ok()? == now.0,
                    zero.checked_add(end).ok()? == now.1,
                );
                let start = if unmoved.0 { was.0 } else { now.0 };
                let end = if unmoved.1 { was.1 } else { now.1 };
                (start < end).then_some((start, end))
            })
            .unwrap_or(now)
        }
        None => (Rational::ZERO, composition.duration.0),
    };
    let by = was.2 .0.checked_sub(start_offset.0)?;
    if !by.is_zero() {
        ops.push(Op::MoveLayerKeys {
            comp,
            layer: layer.id,
            by,
        });
    }
    if (start, end, start_offset) != was {
        ops.push(Op::SetLayerSpan {
            comp,
            layer: layer.id,
            in_point: CompTime(start),
            out_point: CompTime(end),
            start_offset,
        });
    }
    Ok(ops)
}

pub fn project(comp: &mut Composition) -> Result<Vec<Row>, EditError> {
    let mut rows = Vec::new();
    for layer in &mut comp.layers {
        if let Some(projected) = super::placement::as_sequence(layer)? {
            *layer = projected;
        }
        rows.extend(Row::of(layer)?);
    }
    Ok(rows)
}

pub struct Plan {
    pub comp: Composition,
    pub rows: Vec<Row>,
    pub first: Vec<Op>,
    pub carried: Vec<Uuid>,
    pub gone: Vec<Uuid>,
}

impl Plan {
    pub fn batch(self, original: &Composition) -> Result<Option<Op>, EditError> {
        self.batch_with_ripple(original, ripple::Ripple::default())
    }

    pub fn batch_with_ripple(
        self,
        original: &Composition,
        ripple: ripple::Ripple,
    ) -> Result<Option<Op>, EditError> {
        let comp = self.comp.id;
        let mut ops = self.first;
        let mut added: Vec<(usize, Layer)> = Vec::new();
        let mut under = Vec::new();
        for row in self.rows {
            if self.gone.contains(&row.id) {
                continue;
            }
            let mut clips = row.clips;
            if !row.offset.is_zero() {
                for clip in &mut clips {
                    clip.place_start = clip.place_start.checked_sub(row.offset)?;
                }
            }
            if let Some(original) = self.comp.layers.iter().find(|layer| layer.id == row.id) {
                if row.audible && !original.switches.audible {
                    ops.push(Op::SetLayerAudible {
                        comp,
                        layer: row.id,
                        audible: true,
                    });
                }
                if matches!(&original.kind, LayerKind::Sequence { clips: was } if *was == clips) {
                    continue;
                }
            }
            if let [clip] = &clips[..] {
                if let Some(native) = original
                    .layers
                    .iter()
                    .find(|l| l.id == row.id && !matches!(l.kind, LayerKind::Sequence { .. }))
                {
                    if let Some(next) = super::placement::native_timing(native, clip, row.offset)? {
                        if next.retime != native.retime {
                            ops.push(Op::SetRetimeProperty {
                                comp,
                                layer: row.id,
                                retime: next.retime,
                            });
                        }
                        if (native.in_point, native.out_point, native.start_offset)
                            != (next.in_point, next.out_point, next.start_offset)
                        {
                            ops.push(Op::SetLayerSpan {
                                comp,
                                layer: row.id,
                                in_point: next.in_point,
                                out_point: next.out_point,
                                start_offset: next.start_offset,
                            });
                        }
                        continue;
                    }
                }
            }
            let mut offset = row.offset;
            if let Some(first) = clips
                .iter()
                .map(|clip| clip.place_start)
                .min()
                .filter(|t| t.is_negative())
            {
                offset = offset.checked_add(first)?;
                for clip in &mut clips {
                    clip.place_start = clip.place_start.checked_sub(first)?;
                }
            }
            if let Some(mut layer) = row.fresh {
                layer.start_offset = CompTime(offset);
                if let Some((start, end)) = super::clips_span(&clips) {
                    layer.in_point = CompTime(offset.checked_add(start)?);
                    layer.out_point = CompTime(offset.checked_add(end)?);
                }
                layer.kind = LayerKind::Sequence { clips };
                under.extend(row.under.map(|source| (layer.id, source)));
                added.push((row.at, layer));
                continue;
            }
            let layer = original
                .layers
                .iter()
                .find(|l| l.id == row.id)
                .ok_or(EditError::MissingLayer)?;
            ops.extend(row_ops(
                original,
                layer,
                clips.into_vec(),
                CompTime(offset),
            )?);
        }
        for layer in &self.comp.layers {
            if self.carried.contains(&layer.id) {
                ops.push(Op::SetLayerSpan {
                    comp,
                    layer: layer.id,
                    in_point: layer.in_point,
                    out_point: layer.out_point,
                    start_offset: layer.start_offset,
                });
            }
        }

        added.sort_by_key(|(_, layer)| !layer.audio_only);
        let order = grouped(original, &added, &under)?;
        for (index, layer) in added {
            ops.push(Op::AddLayer {
                comp,
                index,
                layer: Box::new(layer),
            });
        }
        ops.extend(order);
        let gone = self.gone.iter().copied().collect();
        ops.extend(crate::edits::layers::let_go(original, &gone));
        for layer in self.gone {
            ops.push(Op::RemoveLayer { comp, layer });
        }
        ripple.append(original, &mut ops)?;
        if ops.is_empty() {
            return Ok(None);
        }

        Ok(Some(Op::Batch { ops }))
    }
}

fn grouped(
    comp: &Composition,
    added: &[(usize, Layer)],
    under: &[(Uuid, Uuid)],
) -> Result<Option<Op>, EditError> {
    let inside = |id| comp.groups.iter().any(|g| g.members.contains(&id));
    if !under.iter().any(|&(_, source)| inside(source)) {
        return Ok(None);
    }
    let mut after = comp.clone();
    for (index, layer) in added {
        if *index > after.layers.len() {
            return Err(EditError::Stale);
        }
        crate::ops::groups::add_layer(&mut after, *index, layer).map_err(|_| EditError::Stale)?;
    }
    let order = GroupOrder::read(&after).and_then(|mut order| {
        for &(id, source) in under.iter().rev().filter(|(_, source)| inside(*source)) {
            order.remove(id)?;
            let at = order.position(source).ok_or(OpError::UnknownLayer)?;
            let index = at.index + 1;
            order.insert(GroupPosition { index, ..at }, &[id])?;
        }
        Ok(order)
    });
    let order = Box::new(order.map_err(|_| EditError::Stale)?);
    let comp = comp.id;
    Ok(Some(Op::SetGroupOrder { comp, order }))
}

pub struct Resolved {
    pub targets: Vec<(Uuid, Vec<Uuid>)>,
    pub locations: std::collections::BTreeMap<Uuid, (usize, usize)>,
}

impl Resolved {
    pub fn locate(&self, id: &Uuid) -> Result<(usize, usize), EditError> {
        self.locations.get(id).copied().ok_or(EditError::Stale)
    }
}

pub fn select(rows: &[Row], requested: &[Uuid], linked: bool) -> Result<Resolved, EditError> {
    if requested.is_empty() {
        return Err(EditError::Empty);
    }
    let targets = if linked {
        super::selection::components(rows.iter().flat_map(|row| &row.clips), requested)
            .ok_or(EditError::Stale)?
    } else {
        requested.iter().map(|&id| (id, Vec::new())).collect()
    };
    let ids: std::collections::HashSet<_> = targets
        .iter()
        .flat_map(|(id, peers)| std::iter::once(id).chain(peers))
        .copied()
        .collect();
    let mut locations = std::collections::BTreeMap::new();
    for (r, row) in rows.iter().enumerate() {
        for (i, clip) in row
            .clips
            .iter()
            .enumerate()
            .filter(|(_, clip)| ids.contains(&clip.id))
        {
            if row.locked {
                return Err(EditError::Locked(row.id));
            }
            if locations.insert(clip.id, (r, i)).is_some() {
                return Err(EditError::Stale);
            }
        }
    }
    if locations.len() != ids.len()
        || requested
            .iter()
            .copied()
            .collect::<std::collections::HashSet<_>>()
            .len()
            != requested.len()
    {
        return Err(EditError::Stale);
    }
    Ok(Resolved { targets, locations })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
