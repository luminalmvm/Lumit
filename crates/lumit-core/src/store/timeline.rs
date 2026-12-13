use super::*;
use std::collections::BTreeMap;
use uuid::Uuid;

pub struct Change {
    pub start: usize,
    pub removed: usize,
    pub inserted: usize,
}

pub type Changes = BTreeMap<Uuid, Change>;

fn collect(
    op: &Op,
    inverse: &Op,
    id: Uuid,
    changes: &mut Changes,
    spans: &mut Vec<Uuid>,
) -> Option<()> {
    match (op, inverse) {
        (Op::Batch { ops }, Op::Batch { ops: back }) if ops.len() == back.len() => {
            for (step, undo) in ops.iter().zip(back.iter().rev()) {
                collect(step, undo, id, changes, spans)?;
            }
        }
        (Op::SpliceSequence { comp, layer, edit }, _) if *comp == id => {
            let change = Change {
                start: edit.start(),
                removed: edit.removed(),
                inserted: edit.inserted(),
            };
            if changes.insert(*layer, change).is_some() {
                return None;
            }
        }
        (
            Op::SetLayerSpan {
                comp,
                layer,
                start_offset,
                ..
            },
            Op::SetLayerSpan {
                start_offset: old, ..
            },
        ) if *comp == id && start_offset == old => spans.push(*layer),
        _ => return None,
    }
    Some(())
}

fn latest(journal: &Journal, revision: u64, id: Uuid) -> Option<Changes> {
    if journal.shared.is_some() {
        return None;
    }
    let current = |entry: &&JournalEntry| entry.at == revision;
    let (op, inverse) = if let Some(e) = journal
        .group
        .as_ref()
        .and_then(|v| v.last())
        .filter(current)
        .or_else(|| journal.undo.last().filter(current))
    {
        (&e.op, &e.inverse)
    } else {
        let e = journal.redo.last().filter(current)?;
        (&e.inverse, &e.op)
    };
    let mut changes = Changes::new();
    let mut spans = Vec::new();
    collect(op, inverse, id, &mut changes, &mut spans)?;
    spans
        .iter()
        .all(|id| changes.contains_key(id))
        .then_some(changes)
}

pub struct Read {
    pub snapshot: Arc<Document>,
    pub revision: u64,
    pub changes: Option<Changes>,
}

impl DocumentStore {
    pub fn timeline(&self, comp: Uuid, since: Option<u64>) -> Read {
        let journal = self.journal.lock();
        let revision = self.revision();
        let snapshot = self.snapshot();
        let changes = match since {
            Some(last) if last.checked_add(1) == Some(revision) => latest(&journal, revision, comp),
            _ => None,
        };
        Read {
            snapshot,
            revision,
            changes,
        }
    }
}
