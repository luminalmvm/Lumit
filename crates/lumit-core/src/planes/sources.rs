use std::borrow::Cow;
use std::collections::HashSet;

use uuid::Uuid;

use crate::anim::{Animation, Keyframe, Property, SideInterp};
use crate::model::{Document, EffectInstance, Layer, LayerKind, TransformProp};
use crate::ops::Op;
use crate::preset::{shift_keys, shift_property};
use crate::sequence::geometry::shift_mask;
use crate::sequence::placement::layer_map;
use crate::sequence::{Clip, ClipSource};
use crate::time::{CompTime, Rational};

#[must_use]
pub fn instance(layer: &Layer, effect: Uuid) -> Option<&EffectInstance> {
    worn(layer).find(|e| e.id == effect)
}

pub fn worn(layer: &Layer) -> impl Iterator<Item = &EffectInstance> {
    let on_clips = clips(layer).iter().flat_map(|c| &c.effects);
    layer.effects.iter().chain(on_clips)
}

#[must_use]
pub fn of_layer(layer: &Layer) -> Vec<Cow<'_, Layer>> {
    if !matches!(layer.kind, LayerKind::Sequence { .. }) {
        return vec![Cow::Borrowed(layer)];
    }
    let bare = Layer {
        kind: LayerKind::Null,
        ..layer.clone()
    };
    let shown = |item| {
        Cow::Owned(Layer {
            kind: LayerKind::Footage { item },
            ..bare.clone()
        })
    };
    files(layer).into_iter().map(shown).collect()
}

pub fn on_clips(layer: &Layer) -> impl Iterator<Item = Layer> + '_ {
    let worn = clips(layer).iter().filter(|c| !c.effects.is_empty());
    worn.filter_map(|clip| Some(alone(layer, clip, footage(clip)?)))
}

#[must_use]
pub fn files(layer: &Layer) -> Vec<Uuid> {
    let mut seen = HashSet::new();
    let played = clips(layer).iter().filter_map(footage);
    played.filter(|item| seen.insert(*item)).collect()
}

#[must_use]
pub fn shown_by(layer: &Layer) -> Vec<(ClipSource, &[EffectInstance])> {
    let own = layer.effects.as_slice();
    match layer.kind {
        LayerKind::Footage { item } => vec![(ClipSource::Footage(item), own)],
        LayerKind::Precomp { comp } => vec![(ClipSource::Comp(comp), own)],
        _ => {
            let mut out = Vec::new();
            if !own.is_empty() {
                let row = files(layer).into_iter();
                out.extend(row.map(|item| (ClipSource::Footage(item), own)));
            }
            let worn = clips(layer).iter().filter(|c| !c.effects.is_empty());
            out.extend(worn.filter_map(|clip| {
                Some((ClipSource::Footage(footage(clip)?), clip.effects.as_slice()))
            }));
            out
        }
    }
}

#[must_use]
pub fn behind(layer: &Layer, effect: Uuid) -> Option<Cow<'_, Layer>> {
    if layer.effects.iter().any(|e| e.id == effect) {
        let mut all = of_layer(layer);
        return if all.len() == 1 { all.pop() } else { None };
    }
    let clip = wearing(layer, effect)?;
    Some(Cow::Owned(alone(layer, clip, footage(clip)?)))
}

#[must_use]
pub fn item(doc: &Document, layer: &Layer) -> Option<Uuid> {
    let LayerKind::Sequence { clips } = &layer.kind else {
        return match layer.kind {
            LayerKind::Footage { item: id }
            | LayerKind::Solid { def: id }
            | LayerKind::Precomp { comp: id } => Some(id),
            _ => None,
        };
    };
    let source = clips.first()?.source;
    let same = clips
        .iter()
        .all(|c| c.source == source && c.angle.is_none());
    let shown = doc.item(source.id())?;
    (same && !shown.is_private_artwork()).then(|| shown.id())
}

#[must_use]
pub fn file(layer: &Layer) -> Option<Uuid> {
    if let LayerKind::Footage { item } = layer.kind {
        return Some(item);
    }
    unplaced(clips(layer))
}

fn unplaced(run: &[Clip]) -> Option<Uuid> {
    let item = footage(run.first()?)?;
    let plain = |c: &Clip| footage(c) == Some(item) && c.placement.is_none();
    run.iter().all(plain).then_some(item)
}

#[must_use]
pub fn played(layer: &Layer, effect: Uuid) -> Cow<'_, Layer> {
    playing(layer, wearing(layer, effect).map(|c| c.id))
}

#[must_use]
pub fn playing(layer: &Layer, clip: Option<Uuid>) -> Cow<'_, Layer> {
    as_file(layer, clip).map_or(Cow::Borrowed(layer), Cow::Owned)
}

fn as_file(layer: &Layer, worn: Option<Uuid>) -> Option<Layer> {
    let mut run: Vec<&Clip> = clips(layer).iter().collect();
    let item = match worn {
        Some(id) => {
            run.retain(|c| c.id == id);
            footage(run.first()?)?
        }
        None => unplaced(clips(layer))?,
    };
    run.sort_by_key(|c| c.place_start);
    Some(Layer {
        kind: LayerKind::Footage { item },
        retime: timing(&run)?,
        ..standing_for(layer, &run, worn.is_some())?
    })
}

pub(crate) fn drawn(layer: &Layer, effect: Uuid) -> Option<Layer> {
    let clip = wearing(layer, effect)?;
    let kind = match clip.source {
        ClipSource::Footage(item) => LayerKind::Footage { item },
        ClipSource::Comp(comp) => LayerKind::Precomp { comp },
        ClipSource::Solid(def) => LayerKind::Solid { def },
        ClipSource::Adjustment => return None,
    };
    Some(Layer {
        kind,
        retime: None,
        ..standing_for(layer, &[clip], true)?
    })
}

const PLACED: [TransformProp; 16] = [
    TransformProp::AnchorX,
    TransformProp::AnchorY,
    TransformProp::AnchorZ,
    TransformProp::PositionX,
    TransformProp::PositionY,
    TransformProp::PositionZ,
    TransformProp::ScaleX,
    TransformProp::ScaleY,
    TransformProp::ScaleZ,
    TransformProp::Rotation,
    TransformProp::RotationX,
    TransformProp::RotationY,
    TransformProp::OrientationX,
    TransformProp::OrientationY,
    TransformProp::OrientationZ,
    TransformProp::Opacity,
];

#[must_use]
pub fn on_own_clock(layer: &Layer, clip: &Clip) -> Option<Layer> {
    if !clip.fx || !layer.switches.fx {
        return None;
    }
    let by = clip.source_in.checked_sub(clip.place_start).ok()?;
    let mut out = Layer {
        kind: match clip.source {
            ClipSource::Footage(item) => LayerKind::Footage { item },
            ClipSource::Comp(comp) => LayerKind::Precomp { comp },
            ClipSource::Solid(def) => LayerKind::Solid { def },
            ClipSource::Adjustment => LayerKind::Adjustment,
        },
        retime: None,
        graph: clip.graph.as_deref().cloned().unwrap_or_default(),
        ..standing_for(layer, &[clip], true)?
    };
    out.start_offset = CompTime(out.start_offset.0.checked_sub(by).ok()?);
    shift_keys(&mut out.effects, by);
    shift_keys(&mut out.graph.nodes, clip.source_in);
    let mut own = layer.effects.clone();
    shift_keys(&mut own, by);
    out.effects.append(&mut own);
    for prop in PLACED {
        shift_property(out.transform.get_mut(prop)?, by)?;
    }
    Some(out)
}

fn standing_for(layer: &Layer, run: &[&Clip], worn: bool) -> Option<Layer> {
    let (clip, last) = (*run.first()?, *run.last()?);
    let mut out = Layer {
        interpolation: clip.interpolation.clone(),
        ..layer.clone()
    };
    let start = layer.start_offset.0;
    let from = start.checked_add(clip.place_start).ok()?;
    let to = start.checked_add(last.place_end()).ok()?;
    out.in_point = CompTime(from.max(layer.in_point.0));
    out.out_point = CompTime(to.min(layer.out_point.0));
    if worn {
        out.effects = clip.sized_stack();
        shift_keys(&mut out.effects, clip.place_start);
    }
    if let [clip] = run {
        if let Some(p) = &clip.placement {
            out.masks = p.under(&out.masks, clip.place_start).unwrap_or_default();
        }
        let by = clip.source_in.checked_sub(clip.place_start).ok()?;
        for mask in &mut out.masks {
            shift_mask(mask, by)?;
        }
        for mask in &clip.masks {
            let mut mask = mask.clone();
            shift_mask(&mut mask, clip.source_in)?;
            out.masks.push(mask);
        }
    }
    Some(out)
}

fn timing(run: &[&Clip]) -> Option<Option<Property>> {
    if let [clip] = run {
        if let Some(map) = &clip.retime {
            return Some(Some(layer_map(map.clone(), clip.place_start).ok()?));
        }
        if clip.source_in == clip.place_start {
            return Some(None);
        }
    }
    let mut keys = Vec::with_capacity(2 * run.len());
    for (i, clip) in run.iter().enumerate() {
        let end = clip.place_end();
        let end = run.get(i + 1).map_or(end, |next| end.min(next.place_start));
        keys.extend(shown_keys(clip, end)?);
    }
    Some(Some(Property {
        animation: Animation::Keyframed(keys),
        extra: Default::default(),
    }))
}

fn shown_keys(clip: &Clip, end: Rational) -> Option<Vec<Keyframe>> {
    let start = clip.place_start;
    let straight = |time: Rational| Keyframe {
        time,
        value: clip.source_time(time.to_f64()),
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    let Some(map) = &clip.retime else {
        return Some(vec![straight(start), straight(end)]);
    };
    let mut map = layer_map(map.clone(), start).ok()?;
    map.cut_preserving_shape(start);
    map.cut_preserving_shape(end);
    match map.animation {
        Animation::Static(_) => Some(vec![straight(start), straight(end)]),
        Animation::Keyframed(mut keys) => {
            keys.retain(|k| k.time >= start && k.time <= end);
            (!keys.is_empty()).then_some(keys)
        }
        Animation::Expression(_) | Animation::Layered(_) => None,
    }
}

pub fn stack_mut(layer: &mut Layer, effect: Uuid) -> &mut Vec<EffectInstance> {
    if let LayerKind::Sequence { clips } = &mut layer.kind {
        if let Some(clip) = clips.iter_mut().find(|c| wears(c, effect)) {
            return &mut clip.effects;
        }
    }
    &mut layer.effects
}

pub fn each_stack_mut(layer: &mut Layer, f: &mut dyn FnMut(&mut Vec<EffectInstance>)) {
    f(&mut layer.effects);
    if let LayerKind::Sequence { clips } = &mut layer.kind {
        let worn = clips.iter_mut().filter(|c| !c.effects.is_empty());
        worn.for_each(|c| f(&mut c.effects));
    }
}

pub fn rewrite(
    comp: Uuid,
    layer: &Layer,
    effect: Uuid,
    edit: impl FnOnce(&mut Vec<EffectInstance>),
) -> Op {
    let mut next = layer.clone();
    edit(stack_mut(&mut next, effect));
    match (wearing(layer, effect), next.kind) {
        (Some(_), LayerKind::Sequence { clips }) => Op::SetSequenceClips {
            comp,
            layer: layer.id,
            clips: clips.to_vec(),
        },
        _ => Op::SetLayerEffects {
            comp,
            layer: layer.id,
            effects: next.effects,
        },
    }
}

#[must_use]
pub fn wearing(layer: &Layer, effect: Uuid) -> Option<&Clip> {
    clips(layer).iter().find(|c| wears(c, effect))
}

fn wears(clip: &Clip, effect: Uuid) -> bool {
    clip.effects.iter().any(|e| e.id == effect)
}

pub(super) fn shown_between(
    layer: &Layer,
    fx: &EffectInstance,
    (from, to): (f64, f64),
) -> Option<(f64, f64)> {
    let effect = fx.id;
    if !matches!(layer.kind, LayerKind::Sequence { .. }) {
        return Some((layer.source_time_at(from), layer.source_time_at(to)));
    }
    let own = layer.effects.iter().any(|e| e.id == effect);
    let read = clips(layer).iter().filter(|c| own || wears(c, effect));
    let mut out: Option<(f64, f64)> = None;
    for clip in read {
        let (start, end) = (clip.place_start.to_f64(), clip.place_end().to_f64());
        let (a, b) = (from.max(start), to.min(end));
        if a >= end || b < a {
            continue;
        }
        let turns = super::has_clip_frames(fx)
            .then(|| clip.source_turns())
            .into_iter()
            .flatten()
            .map(|time| start + time.to_f64())
            .filter(|&time| a < time && time < b);
        for time in [a, b].into_iter().chain(turns) {
            let source = clip.held_source_time(time);
            let (low, high) = out.unwrap_or((f64::MAX, f64::MIN));
            out = Some((low.min(source), high.max(source)));
        }
    }
    out
}

pub(crate) fn clips(layer: &Layer) -> &[Clip] {
    match &layer.kind {
        LayerKind::Sequence { clips } => clips,
        _ => &[],
    }
}

fn footage(clip: &Clip) -> Option<Uuid> {
    match clip.source {
        ClipSource::Footage(item) => Some(item),
        ClipSource::Comp(_) | ClipSource::Solid(_) | ClipSource::Adjustment => None,
    }
}

fn alone(layer: &Layer, clip: &Clip, item: Uuid) -> Layer {
    Layer {
        kind: LayerKind::Footage { item },
        effects: clip.effects.clone(),
        masks: Vec::new(),
        ..layer.clone()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
