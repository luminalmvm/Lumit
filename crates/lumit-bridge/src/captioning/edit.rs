use super::*;

pub(crate) fn protected(cue: &Cue) -> bool {
    cue.extra.contains_key("authored")
        || cue.extra.contains_key("untimed")
        || cue.extra.contains_key("override")
        || cue.offset.is_some()
        || cue.words.iter().any(|w| w.emphasis)
}

fn retimed(old: &Cue, text: &str) -> Cue {
    let mut next = old.clone();
    next.words.clear();
    next.breaks.clear();
    let mut tokens = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if !tokens.is_empty() {
            next.breaks.push(tokens.len())
        }
        tokens.extend(line.split_whitespace());
    }
    let folded = |s: &str| {
        s.chars()
            .filter(|x| x.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    let prefix = old
        .words
        .iter()
        .zip(&tokens)
        .take_while(|(w, t)| folded(&w.text) == folded(t))
        .count();
    let suffix = old.words[prefix..]
        .iter()
        .rev()
        .zip(tokens[prefix..].iter().rev())
        .take_while(|(w, t)| folded(&w.text) == folded(t))
        .count();
    let len = tokens.len();
    let from = prefix
        .checked_sub(1)
        .map_or(old.start, |p| old.words[p].end);
    let to = old
        .words
        .get(old.words.len() - suffix)
        .map_or(old.end, |w| w.start)
        .max(from);
    for (i, t) in tokens.into_iter().enumerate() {
        let changed = i >= prefix && i < len - suffix;
        let word = if i >= len - suffix {
            old.words.get(old.words.len() - (len - i))
        } else if !changed || len == old.words.len() {
            old.words.get(i)
        } else {
            None
        };
        let mut w = word.cloned().unwrap_or(CueWord {
            text: String::new(),
            start: old.start,
            end: old.end,
            speaker: old.words.first().and_then(|w| w.speaker),
            emphasis: false,
        });
        w.text = t.to_owned();
        if changed {
            w.start = from;
            w.end = to;
        }
        next.words.push(w)
    }
    if prefix + suffix < len {
        next.extra.insert("untimed".into(), true.into());
    }
    next.extra.insert("override".into(), true.into());
    next
}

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
    let mut next = retimed(&old, &text);
    if next.breaks.is_empty() {
        next = next.rebroken(&held.captions.limits);
    }
    commit_cues(layer, index as usize, 1, vec![next])
}

fn clock_span(
    held: &Held,
    item: Option<Uuid>,
    start: f64,
    end: f64,
) -> Result<(Rational, Rational), BridgeError> {
    if end <= start {
        return Err(BridgeError::InvalidTime);
    }
    let (a, _) = clock_at(held, item, start).ok_or(BridgeError::InvalidTime)?;
    let (b, _) = clock_at(held, item, end.next_down()).ok_or(BridgeError::InvalidTime)?;
    if a == b {
        return Err(BridgeError::InvalidTime);
    }
    Ok((a.min(b), a.max(b)))
}

pub(crate) fn set_span(
    layer: &LayerReference,
    index: u32,
    start: crate::api::effect::BridgeRational,
    end: crate::api::effect::BridgeRational,
) -> Result<(), BridgeError> {
    let held = held(layer)?;
    let mut next = cue(&held, index)?;
    let (start, end) = (time_of(start)?.to_f64(), time_of(end)?.to_f64());
    let (start, end) = clock_span(&held, next.item, start, end)?;
    // Never into a neighbour of the same footage.
    let (low, high) = neighbours(&held.captions, index as usize, next.item);
    next.start = start.max(low);
    next.end = end.min(high).max(next.start);
    next.extra.insert("display_span".into(), true.into());
    commit_cues(layer, index as usize, 1, vec![next])
}

/// How far a cue of `item` may reach before it meets the cues either side of
/// it on the same clock.
fn neighbours(captions: &Captions, index: usize, item: Option<Uuid>) -> (Rational, Rational) {
    let me = captions.cues.get(index);
    let mut low = Rational::ZERO;
    let mut high = Rational::new(i64::MAX / 2, 1).unwrap_or(Rational::ONE);
    for (i, other) in captions.cues.iter().enumerate() {
        if i == index || other.item != item {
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

pub(crate) fn split(layer: &LayerReference, index: u32, at_word: u32) -> Result<(), BridgeError> {
    let held = held(layer)?;
    let old = cue(&held, index)?;
    let k = at_word as usize;
    let at = if old.extra.contains_key("untimed") && k > 0 && k < old.words.len() {
        let span = old
            .end
            .checked_sub(old.start)
            .map_err(|_| BridgeError::InvalidTime)?;
        let fraction = Rational::from_i128(k as i128, old.words.len() as i128)
            .map_err(|_| BridgeError::InvalidTime)?;
        span.checked_mul(fraction)
            .and_then(|d| old.start.checked_add(d))
            .map_err(|_| BridgeError::InvalidTime)?
    } else {
        old.words.get(k).ok_or(BridgeError::NothingToSplit)?.start
    };
    partition(layer, &held, index as usize, old, k, at)
}

fn partition(
    layer: &LayerReference,
    held: &Held,
    index: usize,
    mut old: Cue,
    k: usize,
    at: Rational,
) -> Result<(), BridgeError> {
    if k == 0 || k >= old.words.len() || at <= old.start || at >= old.end {
        return Err(BridgeError::NothingToSplit);
    }
    let limits = &held.captions.limits;
    if old.extra.contains_key("untimed") {
        for (i, w) in old.words.iter_mut().enumerate() {
            let (lo, hi) = if i < k {
                (old.start, at)
            } else {
                (at, old.end)
            };
            w.start = w.start.clamp(lo, hi);
            w.end = w.end.clamp(lo, hi);
        }
    }
    let first = Cue {
        end: at,
        words: old.words[..k].to_vec(),
        breaks: Vec::new(),
        ..old.clone()
    }
    .rebroken(limits);
    let second = Cue {
        start: at,
        words: old.words[k..].to_vec(),
        breaks: Vec::new(),
        label: None,
        ..old.clone()
    }
    .rebroken(limits);
    commit_cues(layer, index, 1, vec![first, second])
}

pub(crate) fn split_at(
    layer: &LayerReference,
    at: crate::api::effect::BridgeRational,
) -> Result<(), BridgeError> {
    let held = held(layer)?;
    let t = time_of(at)?.to_f64();
    let context = lumit_core::expression::ExpressionContext {
        document: Arc::clone(&held.doc),
        comp: Some(layer.comp_id),
        layer: Some(layer.layer_id),
        comp_time: t,
        current_depth: 0,
        inputs: None,
    };
    let shown = show::at(&held.captions, &context);
    let index = shown.cue.ok_or(BridgeError::NothingToSplit)?;
    let old = held
        .captions
        .cues
        .get(index)
        .ok_or(BridgeError::NothingToSplit)?;
    if old.extra.contains_key("untimed") && old.words.len() > 1 {
        let (at, _) = clock_at(&held, old.item, t).ok_or(BridgeError::InvalidTime)?;
        let fraction = (at.to_f64() - old.start.to_f64()) / (old.end.to_f64() - old.start.to_f64());
        let k = ((fraction * old.words.len() as f64).ceil() as usize).clamp(1, old.words.len() - 1);
        return partition(layer, &held, index, old.clone(), k, at);
    }
    let lt = t - held.layer.start_offset.0.to_f64();
    let after = shown
        .words
        .iter()
        .position(|w| w.start >= lt)
        .ok_or(BridgeError::NothingToSplit)?;
    let k = *shown.places.get(after).ok_or(BridgeError::NothingToSplit)?;
    split(
        layer,
        u32::try_from(index).unwrap_or(u32::MAX),
        u32::try_from(k).unwrap_or(0),
    )
}

pub(crate) fn merge(layer: &LayerReference, first: u32, count: u32) -> Result<(), BridgeError> {
    let held = held(layer)?;
    let (from, to) = (first as usize, first as usize + count as usize);
    let run = held
        .captions
        .cues
        .get(from..to)
        .ok_or(BridgeError::InvalidItem)?;
    if run.len() < 2 || run.iter().any(|c| c.item != run[0].item) {
        return Err(BridgeError::NothingToSplit);
    }
    let mut words: Vec<CueWord> = run.iter().flat_map(|c| c.words.iter().cloned()).collect();
    words.sort_by_key(|w| w.start);
    let mut merged = Cue {
        start: run.iter().map(|c| c.start).min().unwrap_or(run[0].start),
        end: run.iter().map(|c| c.end).max().unwrap_or(run[0].end),
        words,
        breaks: Vec::new(),
        ..run[0].clone()
    }
    .rebroken(&held.captions.limits);
    for key in ["untimed", "override", "display_span"] {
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
    let t = time_of(at)?.to_f64();
    let source = source_of(&held.comp, &held.captions);
    let item = source
        .and_then(|s| show::heard_at(&held.doc, s, t, &|_, _| true))
        .map(|heard| heard.item);
    if source.is_some() && item.is_none() {
        return Err(BridgeError::NoClipThere);
    }
    let (start, _) = clock_at(&held, item, t).ok_or(BridgeError::InvalidTime)?;
    let typed = Rational::new(TYPED_SECONDS, 1).unwrap_or(Rational::ONE);
    let (_, high) = neighbours_of_new(&held.captions, item, start);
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
        item,
        offset: None,
        extra: serde_json::Map::new(),
    };
    let mut fresh = retimed(&blank, if text.trim().is_empty() { "..." } else { &text });
    fresh = fresh.rebroken(&held.captions.limits);
    // After every cue that starts before it, so the list keeps time order.
    let index = held
        .captions
        .cues
        .iter()
        .position(|c| c.item == item && c.start > start)
        .unwrap_or(held.captions.cues.len());
    commit_cues(layer, index, 0, vec![fresh])?;
    Ok(u32::try_from(index).unwrap_or(u32::MAX))
}

fn neighbours_of_new(
    captions: &Captions,
    item: Option<Uuid>,
    start: Rational,
) -> (Rational, Rational) {
    let mut low = Rational::ZERO;
    let mut high = Rational::new(i64::MAX / 2, 1).unwrap_or(Rational::ONE);
    for other in captions.cues.iter().filter(|c| c.item == item) {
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
    // One splice a run, so the journal carries the cues that went and
    // nothing more.
    let ops: Vec<Op> = runs(cues, held.captions.cues.len())
        .into_iter()
        .map(|(at, remove)| Op::EditCaptions {
            comp: layer.comp_id,
            layer: layer.layer_id,
            edit: Box::new(CaptionsEdit::Cues {
                at,
                remove,
                cues: Vec::new(),
            }),
        })
        .collect();
    if ops.is_empty() {
        return Ok(());
    }
    layer.commit(Op::Batch { ops })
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
    let LayerKind::Text { document } = &held.layer.kind else {
        return Err(BridgeError::NotCaptions);
    };
    // The caption box's bottom sits at the layer's position; its top is a box
    // height above. The same margin it keeps from the bottom, kept from the top.
    // The move is in the layer's own pixels, so a scaled layer is allowed for.
    let transform = &held.layer.transform;
    let scale = (transform.scale_y.value_at(0.0) / 100.0).abs().max(0.01);
    let bottom = transform.position_y.value_at(0.0);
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
    let mut items: Vec<Option<Uuid>> = Vec::new();
    for cue in &captions.cues {
        if !items.contains(&cue.item) {
            items.push(cue.item);
        }
    }
    let mut out = Vec::new();
    for item in items {
        let mut ordered = captions
            .cues
            .iter()
            .filter(|c| c.item == item)
            .collect::<Vec<_>>();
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
            while end < ordered.len()
                && !protected(ordered[end])
                && ordered[end].extra.get("stream") == first.extra.get("stream")
            {
                end += 1;
            }
            let words = ordered[begin..end]
                .iter()
                .flat_map(|c| c.words.iter().cloned())
                .collect::<Vec<_>>();
            let low = begin.checked_sub(1).map(|p| ordered[p].end);
            let high = ordered.get(end).map(|c| c.start);
            for mut cue in cues::build(&words, &captions.limits, &names) {
                cue.item = item;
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
        let text = cue.lines().join("\n");
        let (changed, n) = replaced(&text, &find, &with, match_case, whole_word);
        if n == 0 {
            continue;
        }
        count += n;
        let label = cue.label.clone();
        let dashes = cue.dashes;
        let mut fresh = retimed(cue, &strip_marks(&changed, label.as_deref(), dashes));
        fresh.label = label;
        fresh.dashes = dashes;
        *cue = fresh;
    }
    if count > 0 {
        commit_all(layer, next)?;
    }
    Ok(count)
}

fn strip_marks(text: &str, label: Option<&str>, dashes: bool) -> String {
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
    let same = |a: char, b: char| {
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

pub(crate) fn renamed(doc: &Document, speaker: Uuid, name: &str) -> Vec<Op> {
    let mut ops = Vec::new();
    for item in &doc.items {
        let lumit_core::model::ProjectItem::Composition(comp) = item else {
            continue;
        };
        for layer in &comp.layers {
            let LayerKind::Text { document } = &layer.kind else {
                continue;
            };
            let Some(captions) = document.captions.as_ref() else {
                continue;
            };
            let Some(old) = captions.speakers.iter().find(|s| s.id == speaker) else {
                continue;
            };
            let (old_label, new_label) = (format!("{}:", old.name), format!("{name}:"));
            let mut next = (**captions).clone();
            for s in &mut next.speakers {
                if s.id == speaker {
                    s.name = name.to_owned();
                }
            }
            for cue in &mut next.cues {
                if cue.label.as_deref() == Some(old_label.as_str())
                    && cue.words.first().and_then(|w| w.speaker) == Some(speaker)
                {
                    cue.label = Some(new_label.clone());
                }
            }
            ops.push(Op::EditCaptions {
                comp: comp.id,
                layer: layer.id,
                edit: Box::new(CaptionsEdit::Set(Some(Arc::new(next)))),
            });
        }
    }
    ops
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

pub(crate) fn time_word(
    layer: &LayerReference,
    index: u32,
    word: u32,
    start: crate::api::effect::BridgeRational,
    end: crate::api::effect::BridgeRational,
) -> Result<(), BridgeError> {
    let held = held(layer)?;
    let mut next = cue(&held, index)?;
    let (a, b) = (time_of(start)?.to_f64(), time_of(end)?.to_f64());
    let (at, other) = clock_span(&held, next.item, a, b)?;
    let i = word as usize;
    let w = next.words.get_mut(i).ok_or(BridgeError::InvalidItem)?;
    w.start = at.min(other);
    w.end = at.max(other);
    if w.start < next.start || w.end > next.end {
        return Err(BridgeError::InvalidTime);
    }
    for j in (0..i).rev() {
        let until = next.words[j + 1].start;
        let prev = &mut next.words[j];
        prev.end = prev.end.min(until);
        prev.start = prev.start.min(prev.end);
    }
    for j in i + 1..next.words.len() {
        let after = next.words[j - 1].end;
        let w = &mut next.words[j];
        w.start = w.start.max(after);
        w.end = w.end.max(w.start);
    }
    if next.words.iter().all(|w| w.start < w.end)
        && next.words.windows(2).all(|p| p[0].end <= p[1].start)
    {
        next.extra.remove("untimed");
    }
    next.extra.insert("override".into(), true.into());
    commit_cues(layer, index as usize, 1, vec![next])
}

pub(crate) type Correction = (
    Uuid,
    u32,
    Vec<lumit_core::transcript::Word>,
    Vec<lumit_core::transcript::Word>,
);

pub(crate) fn corrections(
    doc: &Document,
    changes: &[Correction],
    updated: &[(Uuid, &lumit_core::transcript::Transcript)],
) -> Vec<Op> {
    let mut ops = vec![];
    for project in &doc.items {
        let lumit_core::model::ProjectItem::Composition(comp) = project else {
            continue;
        };
        for layer in &comp.layers {
            let LayerKind::Text { document } = &layer.kind else {
                continue;
            };
            let Some(captions) = &document.captions else {
                continue;
            };
            if captions.source.is_none() {
                continue;
            }
            let mut next = (**captions).clone();
            let mut touched = false;
            for (item, stream, old, new) in changes {
                if old.is_empty() {
                    continue;
                }
                if old.len() != new.len() && !new.is_empty() {
                    let matched = next
                        .cues
                        .iter()
                        .filter(|c| {
                            c.item == Some(*item)
                                && !c.extra.contains_key("override")
                                && c.extra
                                    .get("stream")
                                    .and_then(|v| v.as_u64())
                                    .is_none_or(|s| s == u64::from(*stream))
                        })
                        .flat_map(|c| &c.words)
                        .filter(|w| {
                            old.iter().any(|was| {
                                w.start == was.start.0 && w.end == was.end.0 && w.text == was.text
                            })
                        })
                        .count();
                    if matched != old.len() {
                        continue;
                    }
                }
                let mut placed = false;
                for cue in &mut next.cues {
                    if cue.item != Some(*item)
                        || cue.extra.contains_key("override")
                        || cue
                            .extra
                            .get("stream")
                            .and_then(|v| v.as_u64())
                            .is_some_and(|s| s != u64::from(*stream))
                    {
                        continue;
                    }
                    let same = |w: &CueWord, was: &lumit_core::transcript::Word| {
                        w.start == was.start.0 && w.end == was.end.0 && w.text == was.text
                    };
                    let mut i = 0;
                    while i < cue.words.len() {
                        let Some(j) = old.iter().position(|w| same(&cue.words[i], w)) else {
                            i += 1;
                            continue;
                        };
                        let emphasis = cue.words[i].emphasis;
                        let replacements = if old.len() == new.len() {
                            &new[j..j + 1]
                        } else if !placed && j == 0 {
                            placed = true;
                            new.as_slice()
                        } else {
                            &[]
                        };
                        let count = replacements.len();
                        cue.words.splice(
                            i..i + 1,
                            replacements.iter().map(|w| CueWord {
                                text: w.text.clone(),
                                start: w.start.0,
                                end: w.end.0,
                                speaker: w.speaker,
                                emphasis,
                            }),
                        );
                        for b in &mut cue.breaks {
                            if *b > i {
                                *b = *b - 1 + count
                            }
                        }
                        cue.breaks.retain(|b| *b > 0 && *b < cue.words.len());
                        cue.breaks.dedup();
                        i += count;
                        touched = true;
                    }
                }
            }
            if touched {
                for cue in &mut next.cues {
                    if cue.extra.contains_key("override") {
                        continue;
                    }
                    if let Some((_, transcript)) =
                        updated.iter().find(|(id, _)| Some(*id) == cue.item)
                    {
                        if cue
                            .extra
                            .get("stream")
                            .and_then(|v| v.as_u64())
                            .is_none_or(|s| s == u64::from(transcript.stream))
                        {
                            make::check_timing(cue, transcript);
                        }
                    }
                }
                next.cues.retain(|c| !c.words.is_empty());
                ops.push(Op::EditCaptions {
                    comp: comp.id,
                    layer: layer.id,
                    edit: Box::new(CaptionsEdit::Set(Some(Arc::new(next)))),
                });
            }
        }
    }
    ops
}

pub(crate) fn align(layer: &LayerReference, indices: Vec<u32>) -> Result<u32, BridgeError> {
    let held = held(layer)?;
    let mut next = (*held.captions).clone();
    let mut count = 0;
    let spoken = lumit_core::sequence::spoken::heard(&held.doc, &held.comp);
    let offset = held.layer.start_offset.0;
    for (index, cue) in next.cues.iter_mut().enumerate() {
        if !indices.is_empty() && !indices.contains(&(index as u32)) {
            continue;
        }
        if cue.words.is_empty() {
            continue;
        }
        let mut candidates = Vec::new();
        if let Some(item) = cue.item {
            if let Some(t) = held.doc.transcripts.get(&item) {
                if cue
                    .extra
                    .get("stream")
                    .and_then(|v| v.as_u64())
                    .is_some_and(|s| s != u64::from(t.stream))
                {
                    continue;
                }
                let range = t.words_between(
                    lumit_core::time::SourceTime(cue.start),
                    lumit_core::time::SourceTime(cue.end),
                );
                for w in &t.words[range] {
                    candidates.push((w.start.0, w.end.0, w));
                }
            }
        } else {
            let a = cue
                .start
                .checked_add(offset)
                .map_err(|_| BridgeError::InvalidTime)?;
            let z = cue
                .end
                .checked_add(offset)
                .map_err(|_| BridgeError::InvalidTime)?;
            let begin = spoken.partition_point(|h| h.start < a);
            for h in spoken[begin..].iter().take_while(|h| h.start < z) {
                if let Some(w) = held
                    .doc
                    .transcripts
                    .get(&h.item)
                    .and_then(|t| t.words.get(h.index))
                {
                    candidates.push((
                        h.start.checked_sub(offset).unwrap_or(cue.start),
                        h.end.checked_sub(offset).unwrap_or(cue.end),
                        w,
                    ));
                }
            }
        }
        let fold = lumit_core::sequence::spoken::fillers::fold;
        let mut matches = candidates.windows(cue.words.len()).filter(|v| {
            v.iter().zip(&cue.words).all(|((a, b, w), target)| {
                !w.extra.contains_key("review")
                    && b > a
                    && !fold(&w.text).is_empty()
                    && fold(&w.text) == fold(&target.text)
            })
        });
        let Some(hit) = matches.next() else { continue };
        if matches.next().is_some() {
            continue;
        }
        for (word, (start, end, _)) in cue.words.iter_mut().zip(hit) {
            word.start = *start;
            word.end = *end;
        }
        cue.extra.remove("untimed");
        cue.extra.insert("authored".into(), true.into());
        count += 1;
    }
    if count > 0 {
        if !Arc::ptr_eq(&held.doc, &layer.document()?) {
            return Err(BridgeError::InvalidItem);
        }
        commit_all(layer, next)?;
    }
    Ok(count)
}
