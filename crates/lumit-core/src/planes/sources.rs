use std::borrow::Cow;

use uuid::Uuid;

use crate::model::{EffectInstance, Layer, LayerKind};
use crate::sequence::{Clip, ClipSource};

#[must_use]
pub fn instance(layer: &Layer, effect: Uuid) -> Option<&EffectInstance> {
    let on_clips = clips(layer).iter().flat_map(|c| &c.effects);
    layer
        .effects
        .iter()
        .chain(on_clips)
        .find(|e| e.id == effect)
}

#[must_use]
pub fn of_layer(layer: &Layer) -> Vec<Cow<'_, Layer>> {
    if !matches!(layer.kind, LayerKind::Sequence { .. }) {
        return vec![Cow::Borrowed(layer)];
    }
    let mut files: Vec<Uuid> = Vec::new();
    for item in clips(layer).iter().filter_map(footage) {
        if !files.contains(&item) {
            files.push(item);
        }
    }
    let shown = |item| {
        Cow::Owned(Layer {
            kind: LayerKind::Footage { item },
            ..layer.clone()
        })
    };
    files.into_iter().map(shown).collect()
}

#[must_use]
pub fn of_clips(layer: &Layer) -> Vec<Cow<'_, Layer>> {
    let worn = clips(layer).iter().filter(|c| !c.effects.is_empty());
    worn.filter_map(|clip| Some(Cow::Owned(alone(layer, clip, footage(clip)?))))
        .collect()
}

#[must_use]
pub fn behind(layer: &Layer, effect: Uuid) -> Option<Cow<'_, Layer>> {
    if layer.effects.iter().any(|e| e.id == effect) {
        let mut all = of_layer(layer);
        return if all.len() == 1 { all.pop() } else { None };
    }
    let clip = clips(layer)
        .iter()
        .find(|c| c.effects.iter().any(|e| e.id == effect))?;
    Some(Cow::Owned(alone(layer, clip, footage(clip)?)))
}

pub(super) fn shown_between(
    layer: &Layer,
    effect: Uuid,
    (from, to): (f64, f64),
) -> Option<(f64, f64)> {
    if !matches!(layer.kind, LayerKind::Sequence { .. }) {
        return Some((layer.source_time_at(from), layer.source_time_at(to)));
    }
    let own = layer.effects.iter().any(|e| e.id == effect);
    let read = clips(layer)
        .iter()
        .filter(|c| own || c.effects.iter().any(|e| e.id == effect));
    let mut out: Option<(f64, f64)> = None;
    for clip in read {
        let (start, end) = (clip.place_start.to_f64(), clip.place_end().to_f64());
        let (a, b) = (from.max(start), to.min(end));
        if a >= end || b < a {
            continue;
        }
        let (a, b) = (clip.held_source_time(a), clip.held_source_time(b));
        let (low, high) = out.unwrap_or((f64::MAX, f64::MIN));
        out = Some((low.min(a).min(b), high.max(a).max(b)));
    }
    out
}

fn clips(layer: &Layer) -> &[Clip] {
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
