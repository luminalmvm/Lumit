use super::*;
use lumit_core::captions::visibility::Visibility;

pub(super) fn compatible(left: &Cue, right: &Cue) -> bool {
    !left.words.is_empty() && !right.words.is_empty()
}

pub(super) fn divide(left: &mut Cue, right: &mut Cue, k: usize, labels: SpeakerLabels) {
    let boundary = left.words.len();
    left.breaks
        .extend(right.breaks.drain(..).map(|i| boundary + i));
    left.words.append(&mut right.words);
    right.words = left.words.split_off(k);
    right.breaks = left
        .breaks
        .split_off(left.breaks.partition_point(|&b| b <= k));
    left.breaks.retain(|&b| b < k);
    for b in &mut right.breaks {
        *b -= k;
    }
    if labels == SpeakerLabels::Dashes || left.dashes || right.dashes {
        for cue in [left, right] {
            cue.dashes = cue.words.windows(2).any(|p| p[0].speaker != p[1].speaker);
            if cue.dashes {
                cue.breaks.extend(
                    cue.words
                        .windows(2)
                        .enumerate()
                        .filter_map(|(i, p)| (p[0].speaker != p[1].speaker).then_some(i + 1)),
                );
                cue.breaks.sort_unstable();
                cue.breaks.dedup();
            }
        }
    }
}

pub(crate) fn move_word(
    layer: &LayerReference,
    index: u32,
    previous: bool,
) -> Result<u32, BridgeError> {
    let first = if previous {
        index.checked_sub(1).ok_or(BridgeError::InvalidItem)?
    } else {
        index
    };
    let held = held(layer)?;
    let left = held
        .captions
        .cues
        .get(first as usize)
        .ok_or(BridgeError::InvalidItem)?;
    let count = left.words.len();
    let k = if previous {
        count + 1
    } else {
        count.saturating_sub(1)
    };
    regroup(layer, &held, first as usize, k)?;
    Ok(if previous || k == 0 { first } else { first + 1 })
}

pub(crate) fn boundary(
    layer: &LayerReference,
    first: u32,
    left_words: u32,
) -> Result<(), BridgeError> {
    let held = held(layer)?;
    let index = first as usize;
    let pair = held
        .captions
        .cues
        .get(index..index + 2)
        .ok_or(BridgeError::InvalidItem)?;
    if pair[0].end != pair[1].start {
        return Err(BridgeError::InvalidTime);
    }
    regroup(layer, &held, index, left_words as usize)
}

fn regroup(layer: &LayerReference, held: &Held, first: usize, k: usize) -> Result<(), BridgeError> {
    let pair = held
        .captions
        .cues
        .get(first..first + 2)
        .ok_or(BridgeError::InvalidItem)?;
    let (mut left, mut right) = (pair[0].clone(), pair[1].clone());
    if !compatible(&left, &right) {
        return Err(BridgeError::InvalidItem);
    }
    if k == left.words.len() {
        return Ok(());
    }
    let mut a = Visibility::read(&left);
    let mut b = Visibility::read(&right);
    let total = left.words.len() + right.words.len();
    if k > total {
        return Err(BridgeError::InvalidItem);
    }
    if k == 0 || k == total {
        return edit::merge(layer, first as u32, 2);
    }
    divide(
        &mut left,
        &mut right,
        k,
        held.captions.limits.speaker_labels,
    );
    let (Some(last), Some(next)) = (left.words.last(), right.words.first()) else {
        return Err(BridgeError::InvalidItem);
    };
    if last.end > next.start || last.start >= last.end || next.start >= next.end {
        return Err(BridgeError::InvalidTime);
    }
    let edge =
        |when: Rational, shift: Option<Rational>| shift.and_then(|v| when.checked_add(v).ok());
    right.start = edge(next.start, b.start).unwrap_or(next.start);
    left.end = edge(last.end, a.end)
        .unwrap_or(right.start)
        .min(right.start);
    if left.end <= left.start || right.start >= right.end {
        a.end = None;
        b.start = None;
        left.end = next.start;
        right.start = next.start;
    }
    if left.end <= left.start || right.start >= right.end {
        return Err(BridgeError::InvalidTime);
    }
    a.store(&mut left);
    b.store(&mut right);
    let rows = [left, right]
        .into_iter()
        .map(|mut cue| {
            cue.extra.remove("original_span");
            cue
        })
        .collect();
    commit_cues(layer, first, 2, rows)
}
