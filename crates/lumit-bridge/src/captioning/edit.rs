use super::*;
use lumit_core::captions::visibility::Visibility;

pub(crate) fn protected(cue: &Cue) -> bool {
    cue.extra.contains_key("authored")
        || cue.extra.contains_key("untimed")
        || cue.extra.contains_key("override")
        || cue.offset.is_some()
}

use lumit_core::captions::wording::retimed;
pub(crate) fn set_text(
    layer: &LayerReference,
    index: u32,
    text: String,
) -> Result<(), BridgeError> {
    let held = held(layer)?;
    let old = cue(&held, index)?;
    if text.trim().is_empty() {
        return commit_cues(layer, index as usize, 1, Vec::new());
    }
    let next = retimed(&old, &text);
    commit_cues(layer, index as usize, 1, vec![next])
}

pub(super) fn neighbours(captions: &Captions, index: usize) -> (Rational, Rational) {
    let me = captions.cues.get(index);
    let mut low = Rational::ZERO;
    let mut high = Rational::new(i64::MAX / 2, 1).unwrap_or(Rational::ONE);
    for (i, other) in captions.cues.iter().enumerate() {
        if i == index {
            continue;
        }
        if let Some(me) = me {
            if other.end <= me.start {
                low = low.max(other.end);
            } else if other.start >= me.end {
                high = high.min(other.start);
            }
        }
    }
    (low, high)
}

pub(crate) fn merge(layer: &LayerReference, first: u32, count: u32) -> Result<(), BridgeError> {
    let held = held(layer)?;
    let (from, to) = (first as usize, first as usize + count as usize);
    let run = held
        .captions
        .cues
        .get(from..to)
        .ok_or(BridgeError::InvalidItem)?;
    if run.len() < 2
        || run
            .windows(2)
            .any(|p| !super::grouping::compatible(&p[0], &p[1]))
    {
        return Err(BridgeError::NothingToSplit);
    }
    let mut parts: Vec<_> = run
        .iter()
        .flat_map(|cue| {
            cue.words
                .iter()
                .enumerate()
                .map(move |(i, word)| (word, cue.breaks.binary_search(&i).is_ok()))
        })
        .collect();
    parts.sort_by_key(|(word, _)| word.start);
    let dashes = run.iter().any(|cue| cue.dashes)
        || (held.captions.limits.speaker_labels == SpeakerLabels::Dashes
            && parts.windows(2).any(|p| p[0].0.speaker != p[1].0.speaker));
    let breaks = parts
        .windows(2)
        .enumerate()
        .filter_map(|(i, p)| {
            (p[1].1 || dashes && p[0].0.speaker != p[1].0.speaker).then_some(i + 1)
        })
        .collect();
    let mut merged = Cue {
        start: run.iter().map(|c| c.start).min().unwrap_or(run[0].start),
        end: run.iter().map(|c| c.end).max().unwrap_or(run[0].end),
        words: parts.into_iter().map(|(word, _)| word.clone()).collect(),
        breaks,
        dashes,
        ..run[0].clone()
    };
    let last = run.last().ok_or(BridgeError::NothingToSplit)?;
    Visibility {
        start: Visibility::read(&run[0]).start,
        end: Visibility::read(last).end,
    }
    .store(&mut merged);
    merged.extra.remove("original_span");
    for key in ["untimed", "override"] {
        if run.iter().any(|c| c.extra.contains_key(key)) {
            merged.extra.insert(key.into(), true.into());
        }
    }
    commit_cues(layer, from, run.len(), vec![merged])
}

pub(crate) fn add(
    layer: &LayerReference,
    at: crate::api::effect::BridgeRational,
    text: String,
) -> Result<u32, BridgeError> {
    let held = held(layer)?;
    let start = local_time(&held, time_of(at)?)?.max(Rational::ZERO);
    let typed = Rational::new(TYPED_SECONDS, 1).unwrap_or(Rational::ONE);
    let (_, high) = neighbours_of_new(&held.captions, start);
    let end = start.checked_add(typed).unwrap_or(start).min(high);
    if end <= start {
        return Err(BridgeError::InvalidTime);
    }
    let blank = Cue {
        start,
        end,
        words: Vec::new(),
        breaks: Vec::new(),
        label: None,
        dashes: false,
        item: None,
        offset: None,
        extra: serde_json::Map::new(),
    };
    let fresh = retimed(&blank, if text.trim().is_empty() { "..." } else { &text });
    // After every cue that starts before it, so the list keeps time order.
    let index = held
        .captions
        .cues
        .iter()
        .position(|c| c.start > start)
        .unwrap_or(held.captions.cues.len());
    commit_cues(layer, index, 0, vec![fresh])?;
    Ok(u32::try_from(index).unwrap_or(u32::MAX))
}

fn neighbours_of_new(captions: &Captions, start: Rational) -> (Rational, Rational) {
    let mut low = Rational::ZERO;
    let mut high = Rational::new(i64::MAX / 2, 1).unwrap_or(Rational::ONE);
    for other in &captions.cues {
        if other.end <= start {
            low = low.max(other.end);
        } else if other.start >= start {
            high = high.min(other.start);
        } else {
            // Inside another cue: no room at all.
            high = start;
        }
    }
    (low, high)
}

/// The cues at `indices` below `len` as runs of neighbours, each its first
/// index and its length, the last run first so each index still names the
/// cue it named.
fn runs(mut indices: Vec<u32>, len: usize) -> Vec<(usize, usize)> {
    indices.sort_unstable();
    indices.dedup();
    let mut out: Vec<(usize, usize)> = Vec::new();
    for i in indices.into_iter().map(|i| i as usize).filter(|&i| i < len) {
        match out.last_mut() {
            Some((at, n)) if *at + *n == i => *n += 1,
            _ => out.push((i, 1)),
        }
    }
    out.reverse();
    out
}

pub(crate) fn remove(layer: &LayerReference, cues: Vec<u32>) -> Result<(), BridgeError> {
    let held = held(layer)?;
    let mut next = (*held.captions).clone();
    for (at, count) in runs(cues, next.cues.len()) {
        next.cues.drain(at..at + count);
    }
    commit_all(layer, next)
}

pub(crate) fn set_breaks(
    layer: &LayerReference,
    index: u32,
    breaks: Vec<u32>,
) -> Result<(), BridgeError> {
    let held = held(layer)?;
    let mut next = cue(&held, index)?;
    let mut breaks: Vec<usize> = breaks
        .into_iter()
        .map(|b| b as usize)
        .filter(|&b| b > 0 && b < next.words.len())
        .collect();
    breaks.sort_unstable();
    breaks.dedup();
    next.breaks = breaks;
    commit_cues(layer, index as usize, 1, vec![next])
}

pub(crate) fn set_offset(
    layer: &LayerReference,
    index: u32,
    x: f64,
    y: f64,
) -> Result<(), BridgeError> {
    let held = held(layer)?;
    let mut next = cue(&held, index)?;
    let moved = x.is_finite() && y.is_finite() && (x != 0.0 || y != 0.0);
    next.offset = moved.then_some([x, y]);
    commit_cues(layer, index as usize, 1, vec![next])
}

/// Raise captions to the top of the picture, or put them back down, in one
/// undo step. Raised, each moves up by the distance from where the layer puts
/// its last line to the same margin from the top.
pub(crate) fn raise(
    layer: &LayerReference,
    cues: Vec<u32>,
    raised: bool,
) -> Result<(), BridgeError> {
    let held = held(layer)?;
    let document = titles::template(&held.doc, &held.layer)
        .or_else(|| titles::kept_layer(&held.layer).cloned())
        .ok_or(BridgeError::NotCaptions)?;
    // The caption box's bottom sits at the layer's position; its top is a box
    // height above. The same margin it keeps from the bottom, kept from the top.
    // The move is in the layer's own pixels, so a scaled layer is allowed for.
    let transform = &held.layer.transform;
    let scale = (transform.scale_y.value_at(0.0) / 100.0).abs().max(0.01);
    let bottom =
        titles::baseline(&held.layer).unwrap_or_else(|| transform.position_y.value_at(0.0));
    let box_height = f64::from(document.paragraph.box_height).max(document.size * 1.2) * scale;
    let margin = (f64::from(held.comp.height) - bottom).max(0.0);
    let up = (margin + box_height - bottom) / scale;
    let offset = (raised && up != 0.0).then_some([0.0, up]);
    let len = held.captions.cues.len();
    if cues.iter().any(|&i| i as usize >= len) {
        return Err(BridgeError::InvalidItem);
    }
    let runs = runs(cues, len);
    // One run is one splice; scattered ones are one change to the whole list
    // rather than a check of every cue for each.
    let moved = |cue: &Cue| Cue {
        offset,
        ..cue.clone()
    };
    match runs.as_slice() {
        [] => Ok(()),
        &[(at, n)] => {
            let run = held.captions.cues.get(at..at + n).unwrap_or_default();
            commit_cues(layer, at, n, run.iter().map(moved).collect())
        }
        _ => {
            let mut next = (*held.captions).clone();
            for &(at, n) in &runs {
                for cue in next.cues.get_mut(at..at + n).into_iter().flatten() {
                    cue.offset = offset;
                }
            }
            commit_all(layer, next)
        }
    }
}

pub(crate) fn set_emphasis(
    layer: &LayerReference,
    index: u32,
    word: u32,
    on: bool,
) -> Result<(), BridgeError> {
    let held = held(layer)?;
    let mut next = cue(&held, index)?;
    let word = next
        .words
        .get_mut(word as usize)
        .ok_or(BridgeError::InvalidItem)?;
    word.emphasis = on;
    commit_cues(layer, index as usize, 1, vec![next])
}

pub(crate) fn set_limits(
    layer: &LayerReference,
    limits: BridgeCaptionLimits,
    rebuild: bool,
) -> Result<(), BridgeError> {
    let held = held(layer)?;
    let mut next = (*held.captions).clone();
    next.limits = limits_in(&held.comp, &limits);
    if rebuild {
        next.cues = rebuilt(&next);
    }
    commit_all(layer, next)
}

fn rebuilt(captions: &Captions) -> Vec<Cue> {
    let names = |id: Uuid| {
        captions
            .speakers
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.name.clone())
    };
    let mut out = Vec::new();
    {
        let mut ordered = captions.cues.iter().collect::<Vec<_>>();
        ordered.sort_by_key(|c| c.start);
        let mut begin = 0;
        while begin < ordered.len() {
            let first = ordered[begin];
            if protected(first) {
                out.push(first.clone());
                begin += 1;
                continue;
            }
            let mut end = begin + 1;
            while end < ordered.len() && !protected(ordered[end]) {
                end += 1;
            }
            let words = ordered[begin..end]
                .iter()
                .flat_map(|c| c.words.iter().cloned())
                .collect::<Vec<_>>();
            let low = begin.checked_sub(1).map(|p| ordered[p].end);
            let high = ordered.get(end).map(|c| c.start);
            for mut cue in cues::build(&words, &captions.limits, &names) {
                cue.extra = first.extra.clone();
                if let Some(t) = low {
                    cue.start = cue.start.max(t)
                }
                if let Some(t) = high {
                    cue.end = cue.end.min(t)
                }
                if cue.end <= cue.start {
                    return captions.cues.clone();
                }
                out.push(cue)
            }
            begin = end;
        }
    }
    out
}

pub(crate) fn set_language(layer: &LayerReference, language: String) -> Result<(), BridgeError> {
    let held = held(layer)?;
    let mut next = (*held.captions).clone();
    next.language = language.trim().to_owned();
    commit_all(layer, next)
}

pub(crate) fn replace(
    layer: &LayerReference,
    find: String,
    with: String,
    match_case: bool,
    whole_word: bool,
) -> Result<u32, BridgeError> {
    if find.is_empty() {
        return Ok(0);
    }
    let held = held(layer)?;
    let mut next = (*held.captions).clone();
    let mut count = 0u32;
    for cue in &mut next.cues {
        let bare = Cue {
            label: None,
            dashes: false,
            ..cue.clone()
        };
        let text = bare.lines().join("\n");
        let (changed, n) = replaced(&text, &find, &with, match_case, whole_word);
        if n == 0 {
            continue;
        }
        count += n;
        *cue = Cue {
            label: cue.label.clone(),
            dashes: cue.dashes,
            ..retimed(&bare, &changed)
        };
    }
    next.cues.retain(|c| !c.words.is_empty());
    if count > 0 {
        commit_all(layer, next)?;
    }
    Ok(count)
}

pub(super) fn strip_marks(text: &str, label: Option<&str>, dashes: bool) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    if let (Some(label), Some(first)) = (label.filter(|l| !l.is_empty()), lines.first_mut()) {
        if let Some(rest) = first.strip_prefix(label) {
            *first = rest.trim_start().to_owned();
        }
    }
    if dashes {
        for line in &mut lines {
            if let Some(rest) = line.strip_prefix("- ") {
                *line = rest.to_owned();
            }
        }
    }
    lines.join("\n")
}

fn replaced(
    text: &str,
    find: &str,
    with: &str,
    match_case: bool,
    whole_word: bool,
) -> (String, u32) {
    let hay: Vec<char> = text.chars().collect();
    let needle: Vec<char> = find.chars().collect();
    let plain = |c: char| if c == '\n' { ' ' } else { c };
    let same = |a: char, b: char| {
        let (a, b) = (plain(a), plain(b));
        if match_case {
            a == b
        } else {
            a.to_lowercase().eq(b.to_lowercase())
        }
    };
    let mut out = String::with_capacity(text.len());
    let mut count = 0;
    let mut i = 0;
    while i < hay.len() {
        let fits = i + needle.len() <= hay.len()
            && needle.iter().enumerate().all(|(k, c)| same(hay[i + k], *c));
        let bounded = !whole_word
            || ((i == 0 || !hay[i - 1].is_alphanumeric())
                && hay
                    .get(i + needle.len())
                    .is_none_or(|c| !c.is_alphanumeric()));
        if fits && bounded && !needle.is_empty() {
            out.push_str(with);
            count += 1;
            i += needle.len();
        } else {
            out.push(hay[i]);
            i += 1;
        }
    }
    (out, count)
}

pub(crate) fn changes(
    layer: &LayerReference,
    changes: Vec<crate::api::captions::BridgeCueChange>,
) -> Result<(), BridgeError> {
    let held = held(layer)?;
    let mut next = (*held.captions).clone();
    for change in changes {
        let cue = next
            .cues
            .get_mut(change.index as usize)
            .ok_or(BridgeError::InvalidItem)?;
        if cue.lines().join("\n") != change.original {
            return Err(BridgeError::InvalidItem);
        }
        *cue = retimed(
            cue,
            &strip_marks(&change.replacement, cue.label.as_deref(), cue.dashes),
        );
    }
    next.cues.retain(|c| !c.words.is_empty());
    commit_all(layer, next)
}
