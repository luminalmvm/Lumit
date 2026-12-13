use super::*;

impl DocumentStore {
    pub fn commit(&self, op: Op) -> Result<Arc<Document>, OpError> {
        self.commit_as(op, None, self.journal.lock())
    }

    pub fn commit_over(&self, op: Op, was: &Op) -> Result<Arc<Document>, OpError> {
        self.commit_as(op, Some(was), self.journal.lock())
    }

    pub fn commit_if_current(&self, base: &Arc<Document>, op: Op) -> Result<bool, OpError> {
        let journal = self.journal.lock();
        if !Arc::ptr_eq(base, &self.snapshot()) {
            return Ok(false);
        }
        self.commit_as(op, None, journal)?;
        Ok(true)
    }

    fn commit_as(
        &self,
        op: Op,
        was: Option<&Op>,
        mut journal: parking_lot::MutexGuard<'_, Journal>,
    ) -> Result<Arc<Document>, OpError> {
        let mut doc = Document::clone(&self.snapshot());
        let (op, inverse) = match was {
            Some(_) => land(&mut doc, &op, was)?,
            None => {
                let inverse = apply(&mut doc, &op)?;
                (op, inverse)
            }
        };

        let observed = op.clone();
        let name = op.name().into();
        journal.moved_locally(&op, &inverse);
        let at = self.revision() + 1;
        let entry = JournalEntry {
            playhead: None,
            op,
            inverse,
            name,
            at,
        };

        match journal.group {
            Some(ref mut held) => held.push(entry),
            None => Self::push_step(&mut journal, entry),
        }
        if journal.group.is_some() && journal.group_redo.is_none() {
            journal.group_redo = Some(std::mem::take(&mut journal.redo));
        }
        journal.redo.clear();
        let arc = Arc::new(doc);
        self.current.store(arc.clone());
        self.bump_revision();
        drop(journal);
        self.notify(observed, true);

        Ok(arc)
    }
}
