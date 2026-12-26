use super::*;

/// One file's transcription landing in the project, a passage at a time and
/// then whole.
pub(super) struct Landing<'a> {
    project: Uuid,
    plan: &'a job::Plan,
    cancel: &'a AtomicBool,
    /// The transcript as this run last left it.
    left: Option<Arc<Transcript>>,
    stopped: bool,
}

fn cursor(transcript: &Transcript) -> Option<u64> {
    transcript.extra.get("resume_sample")?.as_u64()
}

impl<'a> Landing<'a> {
    pub(super) fn new(project: Uuid, plan: &'a job::Plan, cancel: &'a AtomicBool) -> Self {
        Self {
            project,
            plan,
            cancel,
            left: None,
            stopped: false,
        }
    }

    /// Add the words heard since the last passage. Once the transcript has
    /// been undone or replaced under the run, no more are written until the
    /// whole of it is.
    pub(super) fn passage(
        &mut self,
        next: Transcript,
        voices: &voices::Voices,
    ) -> Result<(), BridgeError> {
        if self.stopped {
            return Ok(());
        }
        self.publish(|landing, current| {
            let goes_on = match (&landing.left, current) {
                (None, _) => current == landing.plan.previous.as_ref(),
                (Some(left), Some(now)) => now.stream == left.stream && cursor(now) == cursor(left),
                (Some(_), None) => false,
            };
            if !goes_on {
                landing.stopped = true;
                return Ok(None);
            }
            let added = landing.left.is_some();
            let mut merged = merge(landing.plan, current, next, added)?;
            let kept = voices.kept(&merged.speakers);
            if !kept.is_empty() {
                merged.extra.insert(voices::KEPT.into(), kept.into());
            }
            Ok(Some(merged))
        })
    }

    /// Put the whole of what was heard in place, whatever became of the
    /// transcript meanwhile.
    pub(super) fn finish(&mut self, next: Transcript) -> Result<(), BridgeError> {
        self.publish(|landing, current| {
            let plan = landing.plan;
            let resumed = plan.previous.as_ref().and_then(|t| cursor(t)) == Some(plan.from);
            let holds = |now: &&Arc<Transcript>| {
                let reached = now.stream == plan.stream && cursor(now) >= Some(plan.from);
                reached || plan.to.is_some() || (landing.left.is_none() && !resumed)
            };
            let base = current
                .filter(holds)
                .or(landing.left.as_ref())
                .or(plan.previous.as_ref());
            merge(plan, base, next, false).map(Some)
        })
    }

    fn publish(
        &mut self,
        next: impl FnOnce(
            &mut Self,
            Option<&Arc<Transcript>>,
        ) -> Result<Option<Transcript>, BridgeError>,
    ) -> Result<(), BridgeError> {
        let project = {
            let projects = PROJECTS.read().map_err(|_| BridgeError::ReadFailed)?;
            projects.get(&self.project).cloned()
        }
        .ok_or(BridgeError::InvalidProject)?;
        let state = project.write().map_err(|_| BridgeError::WriteFailed)?;
        let live = state.store.snapshot();
        let item = self.plan.item;
        let Some(ProjectItem::Footage(f)) = live.item(item) else {
            return Err(BridgeError::InvalidItem);
        };
        if self.cancel.load(Ordering::Relaxed)
            || FootageReference::resolve_path(&state, f).as_ref() != Some(&self.plan.path)
        {
            return Err(BridgeError::InvalidItem);
        }
        let current = live.transcripts.get(&item);
        let Some(next) = next(self, current)? else {
            return Ok(());
        };
        if current.is_none_or(|now| **now != next) {
            let edit = match current {
                Some(now) => spliced(now, next),
                None => TranscriptEdit::Set(Some(Arc::new(next))),
            };
            let op = Op::EditTranscript {
                item,
                edit: Box::new(edit),
            };
            if self.left.is_some() {
                state.store.commit(op)
            } else {
                state.store.commit_apart(op)
            }
            .map_err(BridgeError::OpError)?;
        }
        self.left = state.store.snapshot().transcripts.get(&item).cloned();
        Ok(())
    }
}

/// The edit that makes `next` of `now`, carrying only the words that differ.
fn spliced(now: &Transcript, mut next: Transcript) -> TranscriptEdit {
    let mut words = std::mem::take(&mut next.words);
    let same = |(a, b): &(&Word, &Word)| a == b;
    let at = now.words.iter().zip(&words).take_while(same).count();
    let after = now.words[at..]
        .iter()
        .rev()
        .zip(words[at..].iter().rev())
        .take_while(same)
        .count();
    words.truncate(words.len() - after);
    TranscriptEdit::Passage {
        at,
        remove: now.words.len() - after - at,
        words: words.split_off(at),
        rest: Box::new(next),
    }
}

/// `next` over `current`: with what it covers replaced, or, when `added`, put
/// beside everything already there.
fn merge(
    plan: &job::Plan,
    current: Option<&Arc<Transcript>>,
    mut next: Transcript,
    added: bool,
) -> Result<Transcript, BridgeError> {
    let mut other = current
        .and_then(|t| t.extra.get("other_streams")?.as_object())
        .cloned()
        .unwrap_or_default();
    let previous = if let Some(active) = current.filter(|t| t.stream != plan.stream) {
        let mut old = (**active).clone();
        old.extra.remove("other_streams");
        other.insert(
            old.stream.to_string(),
            serde_json::to_value(old).map_err(|_| BridgeError::WriteFailed)?,
        );
        other
            .remove(&plan.stream.to_string())
            .filter(|_| !plan.restart)
            .map(serde_json::from_value)
            .transpose()
            .map_err(|_| BridgeError::ReadFailed)?
    } else {
        current.filter(|_| !plan.restart).map(|t| (**t).clone())
    };
    if let Some(old) = previous {
        keep_speakers(&old, &mut next);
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
        if prefix > plan.from && !added {
            next.words.retain(|w| w.end.0 > from);
        }
        let to = plan.to.map(grid).transpose()?;
        let partial = plan.from > 0 || to.is_some();
        if partial && plan.to.is_some() {
            for key in ["resume_sample", voices::KEPT] {
                if let Some(value) = old.extra.get(key) {
                    next.extra.insert(key.into(), value.clone());
                }
            }
        }
        let mut preserved = old
            .words
            .into_iter()
            .filter(|w| {
                added
                    || w.end.0 <= from
                    || to.is_some_and(|t| w.start.0 >= t)
                    || (to.is_none()
                        && (w.extra.contains_key("corrected")
                            || w.extra.contains_key("manual_edges")))
            })
            .collect::<Vec<_>>();
        let mut occupied = BTreeMap::new();
        for p in &preserved {
            occupied
                .entry(p.speaker)
                .or_insert_with(Vec::new)
                .push((p.start, p.end));
        }
        next.words.retain_mut(|w| {
            occupied.get(&w.speaker).is_none_or(|v| {
                let i = v.partition_point(|p| p.1 <= w.start);
                if added && v.last().is_some_and(|p| p.0 <= w.start && p.1 < w.end) {
                    w.start = w.start.max(v[v.len() - 1].1);
                    return true;
                }
                v.get(i).is_none_or(|p| w.end <= p.0)
            })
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
            if !["other_streams", "resume_sample", voices::KEPT].contains(&key.as_str()) {
                next.extra.entry(key).or_insert(value);
            }
        }
    }
    if !other.is_empty() {
        next.extra.insert("other_streams".into(), other.into());
    }
    Ok(next)
}

fn keep_speakers(old: &Transcript, next: &mut Transcript) {
    let mut votes = BTreeMap::new();
    let mut active = Vec::new();
    let mut before = old.words.iter().peekable();
    for word in &next.words {
        while before.peek().is_some_and(|w| w.start <= word.start) {
            if let Some(w) = before.next() {
                active.push(w);
            }
        }
        active.retain(|w| w.end > word.start);
        let mut matches = active
            .iter()
            .filter(|w| active.len() == 1 || w.text == word.text);
        if let (Some(prior), None) = (matches.next(), matches.next()) {
            if let (Some(a), Some(b)) = (prior.speaker, word.speaker) {
                *votes.entry((a, b)).or_insert(0usize) += 1;
            }
        }
    }
    let mut candidates = Vec::new();
    for speaker in &next.speakers {
        for prior in &old.speakers {
            if let Some(&count) = votes.get(&(prior.id, speaker.id)) {
                candidates.push((count, speaker.id, prior));
            }
        }
    }
    candidates.sort_by_key(|(count, _, _)| std::cmp::Reverse(*count));
    let mut used = BTreeMap::new();
    for (_, id, prior) in candidates {
        if used.contains_key(&id) || used.values().any(|v| *v == prior.id) {
            continue;
        }
        if let Some(speaker) = next.speakers.iter_mut().find(|s| s.id == id) {
            let name = std::mem::replace(speaker, prior.clone()).name;
            if let Some(other) = next
                .speakers
                .iter_mut()
                .find(|s| s.id != prior.id && s.name == prior.name)
            {
                other.name = name;
            }
            used.insert(id, prior.id);
        }
    }
    for word in &mut next.words {
        if let Some(id) = word.speaker.and_then(|id| used.get(&id)) {
            word.speaker = Some(*id);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
