use super::*;
use crate::transcript::TranscriptEdit;

pub mod impact;

impl DocumentStore {
    pub fn commit(&self, op: Op) -> Result<Arc<Document>, OpError> {
        self.commit_as(op, false, None, self.journal.lock())
    }

    pub fn commit_apart(&self, op: Op) -> Result<Arc<Document>, OpError> {
        self.commit_as(op, true, None, self.journal.lock())
    }

    pub fn commit_over(&self, op: Op, was: &Op) -> Result<Arc<Document>, OpError> {
        self.commit_as(op, false, Some(was), self.journal.lock())
    }

    pub fn commit_if_current(&self, base: &Arc<Document>, op: Op) -> Result<bool, OpError> {
        let journal = self.journal.lock();
        if !Arc::ptr_eq(base, &self.snapshot()) {
            return Ok(false);
        }
        self.commit_as(op, false, None, journal)?;
        Ok(true)
    }

    fn commit_as(
        &self,
        op: Op,
        apart: bool,
        was: Option<&Op>,
        mut journal: parking_lot::MutexGuard<'_, Journal>,
    ) -> Result<Arc<Document>, OpError> {
        let op = crate::finite::finite(op)?;
        if self.staging.take(&op) {
            return Ok(self.snapshot());
        }
        let mut arc = journal.spares.take(self.snapshot());
        let doc = Arc::make_mut(&mut arc);
        let (op, inverse) = match was {
            Some(_) => land(doc, &op, was)?,
            None => {
                let inverse = apply(doc, &op)?;
                (op, inverse)
            }
        };
        if !apart && was.is_none() && journal.group.is_some() {
            journal.spares.keep(&arc, &op);
        }
        Ok(self.publish(arc, op, inverse, apart, journal))
    }

    fn publish(
        &self,
        arc: Arc<Document>,
        mut op: Op,
        inverse: Op,
        apart: bool,
        mut journal: parking_lot::MutexGuard<'_, Journal>,
    ) -> Arc<Document> {
        let name = op.name().into();
        journal.moved_locally(&op, &inverse);
        let mut kept = whole_transcript(&op, &arc);
        let at = self.revision() + 1;
        if changes_nothing(&op, &inverse) {
            journal.unrecorded = at;
        } else {
            let inverse = Packed::new(inverse, journal.latest());
            let entry = JournalEntry {
                playhead: None,
                op: Packed::copy(kept.as_mut().unwrap_or(&mut op), [&inverse]),
                inverse,
                name,
                at,
            };
            let begun = if apart || journal.group.is_some() {
                None
            } else {
                begun_transcription(&journal, &entry)
            };
            if let Some(step) = begun {
                if step + 1 < journal.undo.len() {
                    journal.unrecorded = at;
                }
                journal.undo[step].op = entry.op;
                journal.undo[step].at = at;
            } else {
                match journal.group {
                    Some(ref mut held) if !apart => held.push(entry),
                    _ => journal.push_step(entry),
                }
                if apart {
                    journal.group_redo = None;
                } else if journal.group.is_some() && journal.group_redo.is_none() {
                    journal.group_redo = Some(std::mem::take(&mut journal.redo));
                }
                journal.redo.clear();
            }
        }
        self.current.store(arc.clone());
        self.bump_revision();
        drop(journal);
        self.notify(op, true);

        arc
    }

    pub fn commit_edit(&self, mut edit: PendingEdit) -> Option<Arc<Document>> {
        let journal = self.journal.lock();
        if !Arc::ptr_eq(&edit.base, &self.snapshot()) || edit.revision != self.revision() {
            return None;
        }
        if edit.changes.is_empty() {
            return Some(edit.base);
        }
        if edit.changes.len() == 1 {
            let (op, inverse) = edit.changes.pop()?;
            if self.staging.take(&op) {
                return Some(edit.base);
            }
            return Some(self.publish(edit.view, op, inverse, false, journal));
        }
        let (ops, mut inverses): (Vec<_>, Vec<_>) = edit.changes.into_iter().unzip();
        let op = Op::Batch { ops };
        if self.staging.take(&op) {
            return Some(edit.base);
        }
        inverses.reverse();
        Some(self.publish(edit.view, op, Op::Batch { ops: inverses }, false, journal))
    }

    pub fn begin_edit(&self) -> PendingEdit {
        let (base, revision) = self.snapshot_and_revision();
        PendingEdit::over(base, revision)
    }
}

pub struct PendingEdit {
    base: Arc<Document>,
    revision: u64,
    view: Arc<Document>,
    changes: Vec<(Op, Op)>,
}

impl PendingEdit {
    pub fn over(base: Arc<Document>, revision: u64) -> Self {
        Self {
            view: base.clone(),
            base,
            revision,
            changes: Vec::new(),
        }
    }

    pub fn restart(&self) -> Self {
        Self::over(self.base.clone(), self.revision)
    }

    pub fn resulting_revision(&self) -> u64 {
        self.revision + u64::from(!self.changes.is_empty())
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn snapshot(&self) -> Arc<Document> {
        self.view.clone()
    }
    pub fn stage(mut self, op: Op) -> Result<Self, OpError> {
        let op = crate::finite::finite(op)?;
        let inverse = apply(Arc::make_mut(&mut self.view), &op)?;
        self.changes.push((op, inverse));
        Ok(self)
    }
}

/// The op that sets the transcript a [`TranscriptEdit::Passage`] left, which is
/// what redo wants once later passages have joined its step.
fn whole_transcript(op: &Op, after: &Document) -> Option<Op> {
    let Op::EditTranscript { item, edit } = op else {
        return None;
    };
    matches!(**edit, TranscriptEdit::Passage { .. }).then(|| Op::EditTranscript {
        item: *item,
        edit: Box::new(TranscriptEdit::Set(after.transcripts.get(item).cloned())),
    })
}

/// The step holding the transcription `next` carries on, so a whole run is one
/// step however many passages it lands in and whatever is edited meanwhile,
/// its own words included.
fn begun_transcription(journal: &Journal, next: &JournalEntry) -> Option<usize> {
    let set = |op: &Op| match op {
        Op::EditTranscript { item, edit } => match edit.as_ref() {
            TranscriptEdit::Set(Some(transcript)) => Some((*item, Arc::clone(transcript))),
            _ => None,
        },
        _ => None,
    };
    let (item, later) = set(next.op.bare())?;
    let (_, before) = set(next.inverse.bare())?;
    let cursor = before.extra.get("resume_sample")?;
    if before.stream != later.stream || before.model != later.model {
        return None;
    }
    let of_item = |step: &JournalEntry| set(step.op.bare()).filter(|(id, _)| *id == item);
    if journal.redo.iter().any(|step| of_item(step).is_some()) {
        return None;
    }
    let (step, (_, held)) = (journal.undo.iter().enumerate())
        .rev()
        .find_map(|(at, step)| Some((at, of_item(step)?)))?;
    (held.extra.get("resume_sample") == Some(cursor)
        && held.stream == before.stream
        && held.model == before.model)
        .then_some(step)
}
