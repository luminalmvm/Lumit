use super::*;
use lumit_core::captions::visibility::Visibility;
pub(crate) fn time_word(
    layer: &LayerReference,
    index: u32,
    word: u32,
    start: crate::api::effect::BridgeRational,
    end: crate::api::effect::BridgeRational,
) -> Result<(), BridgeError> {
    let (a, b) = (time_of(start)?, time_of(end)?);
    let held = held(layer)?;
    let mut next = cue(&held, index)?;
    let (at, other) = (local_time(&held, a)?, local_time(&held, b)?);
    let i = word as usize;
    if at >= other
        || i.checked_sub(1)
            .and_then(|j| next.words.get(j))
            .is_some_and(|w| w.start < w.end && w.end > at)
        || next
            .words
            .get(i + 1)
            .is_some_and(|w| w.start < w.end && w.start < other)
    {
        return Err(BridgeError::InvalidTime);
    }
    let w = next.words.get_mut(i).ok_or(BridgeError::InvalidItem)?;
    w.start = at;
    w.end = other;
    if next.words.iter().all(|w| w.start < w.end)
        && next.words.windows(2).all(|p| p[0].end <= p[1].start)
    {
        next.extra.remove("untimed");
    }

    commit_cues(layer, index as usize, 1, vec![next])
}

pub(crate) fn boundary(
    layer: &LayerReference,
    index: u32,
    word: u32,
    at: crate::api::effect::BridgeRational,
) -> Result<(), BridgeError> {
    let held = held(layer)?;
    let left = cue(&held, index)?;
    let i = word as usize;
    let a = left.words.get(i).ok_or(BridgeError::InvalidItem)?;
    let other = if i + 1 == left.words.len() {
        let right = cue(&held, index.checked_add(1).ok_or(BridgeError::InvalidItem)?)?;
        if !grouping::compatible(&left, &right) {
            return Err(BridgeError::InvalidItem);
        }
        Some(right)
    } else {
        None
    };
    let right = other.as_ref().unwrap_or(&left);
    let j = if other.is_some() { 0 } else { i + 1 };
    let b = right.words.get(j).ok_or(BridgeError::InvalidItem)?;
    let t = time_of(at)?;
    let edge = local_time(&held, t)?;
    if edge <= a.start || edge >= b.end {
        return Err(BridgeError::InvalidTime);
    }
    let mut rows = vec![left];
    rows[0].words[i].end = edge;
    if let Some(right) = other {
        rows.push(right);
    }
    let last = rows.len() - 1;
    rows[last].words[j].start = edge;
    commit_cues(layer, index as usize, rows.len(), rows)
}

pub(crate) fn set_span(
    layer: &LayerReference,
    index: u32,
    start: crate::api::effect::BridgeRational,
    end: crate::api::effect::BridgeRational,
) -> Result<(), BridgeError> {
    let held = held(layer)?;
    let mut next = cue(&held, index)?;
    let (a, b) = (time_of(start)?, time_of(end)?);
    let offset = held.layer.start_offset.0;
    let (start, end) = (local_time(&held, a)?, local_time(&held, b)?);
    let (low, high) = edit::neighbours(&held.captions, index as usize);
    let mut edges = Visibility::read(&next);
    let fps = held.comp.frame_rate.fps();
    let frame = |v: Rational| ((v.to_f64() + offset.to_f64()) * fps - 1e-7).ceil();
    {
        next.extra
            .entry("original_span".to_owned())
            .or_insert_with(|| serde_json::json!([next.start, next.end]));
    }
    if frame(start) != frame(next.start) {
        next.start = start.max(low);
        edges.start = next
            .words
            .first()
            .and_then(|w| next.start.checked_sub(w.start).ok());
    }
    if frame(end) != frame(next.end) {
        next.end = end.min(high);
        edges.end = next
            .words
            .last()
            .and_then(|w| next.end.checked_sub(w.end).ok());
    }
    if next.end <= next.start {
        return Err(BridgeError::InvalidTime);
    }
    edges.store(&mut next);
    commit_cues(layer, index as usize, 1, vec![next])
}

pub(crate) fn reset_edge(layer: &LayerReference, index: u32, end: bool) -> Result<(), BridgeError> {
    let held = held(layer)?;
    let mut next = cue(&held, index)?;
    let mut edges = Visibility::read(&next);
    if (if end {
        edges.end.take()
    } else {
        edges.start.take()
    })
    .is_none()
    {
        return Ok(());
    }
    let (low, high) = edit::neighbours(&held.captions, index as usize);
    let mut auto = next.clone();
    if let Some([a, b]) = next
        .extra
        .get("original_span")
        .and_then(|v| serde_json::from_value::<[Rational; 2]>(v.clone()).ok())
    {
        auto.start = a;
        auto.end = b;
    } else {
        edges.place(&mut auto, &held.captions.limits, Some(high));
    }
    if end {
        next.end = auto.end.min(high);
    } else {
        next.start = auto.start.max(low);
    }
    if next.end <= next.start {
        return Err(BridgeError::InvalidTime);
    }
    edges.store(&mut next);
    commit_cues(layer, index as usize, 1, vec![next])
}
