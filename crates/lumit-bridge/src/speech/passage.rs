use super::*;

pub(super) fn publish(
    project: Uuid,
    plan: &job::Plan,
    expected: Option<&Arc<Transcript>>,
    mut next: Transcript,
    cancel: &AtomicBool,
) -> Result<Arc<Transcript>, BridgeError> {
    let before = document(project)?;
    let current = before.transcripts.get(&plan.item);
    if current != expected {
        let cursor =
            |t: Option<&Arc<Transcript>>| t.and_then(|t| t.extra.get("resume_sample")?.as_u64());
        if cursor(expected).is_none()
            || cursor(expected) != cursor(current)
            || current.is_none_or(|t| t.stream != plan.stream)
        {
            return Err(BridgeError::InvalidItem);
        }
    }
    let mut other = current
        .and_then(|t| t.extra.get("other_streams")?.as_object())
        .cloned()
        .unwrap_or_default();
    let mut previous = current.map(|t| (**t).clone());
    if current.is_some_and(|t| t.stream != plan.stream) {
        if let Some(mut old) = previous.take() {
            old.extra.remove("other_streams");
            other.insert(
                old.stream.to_string(),
                serde_json::to_value(old).map_err(|_| BridgeError::WriteFailed)?,
            );
        }
        previous = other
            .remove(&plan.stream.to_string())
            .map(serde_json::from_value)
            .transpose()
            .map_err(|_| BridgeError::ReadFailed)?;
    }
    if let Some(old) = previous.filter(|_| {
        current.is_some_and(|t| t.stream == plan.stream) || plan.from > 0 || plan.to.is_some()
    }) {
        let grid = |sample| {
            Rational::from_i128(i128::from(sample), i128::from(RATE))
                .map_err(|_| BridgeError::InvalidTime)
        };
        let prefix = if plan.to.is_none() && old.model == next.model {
            old.extra
                .get("resume_sample")
                .and_then(|v| v.as_u64())
                .unwrap_or_default()
        } else {
            0
        };
        let from = grid(plan.from.max(prefix))?;
        if prefix > plan.from {
            next.words.retain(|w| w.end.0 > from);
        }
        let to = plan.to.map(grid).transpose()?;
        let partial = plan.from > 0 || to.is_some();
        if partial && plan.to.is_some() {
            if let Some(sample) = old.extra.get("resume_sample") {
                next.extra.insert("resume_sample".into(), sample.clone());
            }
        }
        let mut preserved = old
            .words
            .into_iter()
            .filter(|w| {
                w.end.0 <= from
                    || to.is_some_and(|t| w.start.0 >= t)
                    || w.extra.contains_key("corrected")
                    || w.extra.contains_key("manual_edges")
            })
            .collect::<Vec<_>>();
        next.words.retain(|w| {
            let i = preserved.partition_point(|p| p.end <= w.start);
            preserved.get(i).is_none_or(|p| w.end <= p.start)
        });
        next.words.append(&mut preserved);
        next.words.sort_by_key(|w| w.start);
        for speaker in old.speakers {
            if let Some(s) = next.speakers.iter_mut().find(|s| s.id == speaker.id) {
                *s = speaker;
            } else if next.words.iter().any(|w| w.speaker == Some(speaker.id)) {
                next.speakers.push(speaker);
            }
        }
        if partial && !old.language.is_empty() {
            next.language = old.language
        }
        for (key, value) in old.extra {
            if key != "other_streams" && key != "resume_sample" {
                next.extra.entry(key).or_insert(value);
            }
        }
    }
    if !other.is_empty() {
        next.extra.insert("other_streams".into(), other.into());
    }
    let mut linked = Vec::new();
    if let (Some(to), Some(old)) = (plan.to, current.filter(|t| t.stream == plan.stream)) {
        let samples = |v| {
            Rational::from_i128(i128::from(v), i128::from(RATE))
                .map_err(|_| BridgeError::InvalidTime)
        };
        let (start, end) = (samples(plan.from)?, samples(to)?);
        let changes = retry_changes(plan.item, old, &next, start, end);
        let updated = [(plan.item, next)];
        linked = crate::captioning::edit::corrections(&before, &changes, &updated);
        let [(_, restored)] = updated;
        next = restored;
    }
    let next = Arc::new(next);
    let projects = PROJECTS.read().map_err(|_| BridgeError::ReadFailed)?;
    let state = projects.get(&project).ok_or(BridgeError::InvalidProject)?;
    let state = state.write().map_err(|_| BridgeError::WriteFailed)?;
    let live = state.store.snapshot();
    let Some(ProjectItem::Footage(f)) = live.item(plan.item) else {
        return Err(BridgeError::InvalidItem);
    };
    if cancel.load(Ordering::Relaxed)
        || FootageReference::resolve_path(&state, f).as_ref() != Some(&plan.path)
        || live.transcripts.get(&plan.item) != current
        || (!linked.is_empty() && !Arc::ptr_eq(&before, &live))
    {
        return Err(BridgeError::InvalidItem);
    }
    let mut op = Op::EditTranscript {
        item: plan.item,
        edit: Box::new(TranscriptEdit::Set(Some(next.clone()))),
    };
    if !linked.is_empty() {
        linked.insert(0, op);
        op = Op::Batch { ops: linked };
    }
    state.store.commit(op).map_err(BridgeError::OpError)?;
    Ok(next)
}

fn retry_changes(
    item: Uuid,
    old: &Transcript,
    next: &Transcript,
    start: Rational,
    end: Rational,
) -> Vec<crate::captioning::edit::Correction> {
    use lumit_core::sequence::spoken::middle;
    let range = |words: &[Word]| {
        words.partition_point(|w| w.end.0 <= start)..words.partition_point(|w| w.start.0 < end)
    };
    let before = &old.words[range(&old.words)];
    let after = &next.words[range(&next.words)];
    let mut changes = Vec::new();
    let mut first = 0;
    for (i, word) in before.iter().enumerate() {
        let until = before.get(i + 1).map_or(after.len(), |following| {
            let cut = middle(word.end.0, following.start.0);
            after.partition_point(|w| middle(w.start.0, w.end.0) < cut)
        });
        let Some(replacement) = after.get(first..until) else {
            continue;
        };
        if !word.extra.contains_key("corrected")
            && !word.extra.contains_key("manual_edges")
            && replacement != std::slice::from_ref(word)
        {
            changes.push((item, old.stream, vec![word.clone()], replacement.to_vec()));
        }
        first = until;
    }
    changes
}
