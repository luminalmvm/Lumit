use super::*;
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

#[derive(Default)]
pub struct Change {
    pub start: usize,
    pub removed: usize,
    pub inserted: usize,
}

pub type Changes = BTreeMap<Uuid, Change>;

impl Change {
    pub fn include_clip(&mut self, index: usize) -> Option<()> {
        self.append(Self {
            start: index,
            removed: 1,
            inserted: 1,
        })
    }

    pub(super) fn append(&mut self, next: Change) -> Option<()> {
        if self.removed == 0 && self.inserted == 0 {
            *self = next;
            return Some(());
        }
        let first = self.start.min(next.start);
        let old_end = self.start.checked_add(self.inserted)?;
        let new_end = next.start.checked_add(next.removed)?;
        self.removed = self
            .removed
            .checked_add(self.start - first)?
            .checked_add(new_end.saturating_sub(old_end))?;
        self.inserted = next
            .inserted
            .checked_add(next.start - first)?
            .checked_add(old_end.saturating_sub(new_end))?;
        self.start = first;
        Some(())
    }
}

fn collect(
    op: &Op,
    inverse: &Op,
    id: Uuid,
    doc: &Document,
    changes: &mut Changes,
    artwork: &mut BTreeSet<Uuid>,
    lists: &mut impl Iterator<Item = (Uuid, Uuid, Change)>,
) -> Option<()> {
    use crate::model::LayerKind;
    if let (Op::Batch { ops }, Op::Batch { ops: back }) = (op, inverse) {
        if ops.len() != back.len() {
            return None;
        }
        for (step, undo) in ops.iter().zip(back.iter().rev()) {
            collect(step, undo, id, doc, changes, artwork, lists)?;
        }
        return Some(());
    }
    let (Some(comp), Some(layer), false) = op.scope() else {
        return None;
    };
    let source = doc.comp(comp)?;
    if comp != id {
        if crate::sequence::ownership::is_artwork(source)
            && !source.is_template()
            && matches!(
                op,
                Op::SetTextDocument { .. }
                    | Op::SetShapeContents { .. }
                    | Op::SetTransformProperty { .. }
                    | Op::SetTransformAxisMode { .. }
                    | Op::SetTransformExpressionSlot { .. }
                    | Op::SetLayerPaint { .. }
                    | Op::SetLayerMasks { .. }
                    | Op::SetLayerPuppet { .. }
            )
        {
            artwork.insert(comp);
            return Some(());
        }
        return None;
    }
    let row = source.layers.iter().find(|row| row.id == layer)?;
    if let LayerKind::Camera {
        solve_link: Some(target),
        ..
    } = row.kind
    {
        changes.entry(target).or_default();
    }
    match (op, inverse) {
        (Op::SpliceSequence { edit, .. }, _) => {
            return changes.entry(layer).or_default().append(Change {
                start: edit.start(),
                removed: edit.removed(),
                inserted: edit.inserted(),
            });
        }
        (Op::SetSequenceClips { .. }, Op::SetSequenceClips { .. }) => {
            let (new, old, edit) = lists.next()?;
            if new != layer || old != layer {
                return None;
            }
            if edit.removed != 0 || edit.inserted != 0 {
                return changes.entry(layer).or_default().append(edit);
            }
        }
        (
            Op::SetLayerSpan { start_offset, .. },
            Op::SetLayerSpan {
                start_offset: old, ..
            },
        ) => {
            if start_offset != old && matches!(row.kind, LayerKind::Sequence { .. }) {
                return None;
            }
        }
        (Op::RenameLayer { .. } | Op::SetLayerTracking { .. }, _) => {
            for child in source.layers.iter().filter(|l| l.parent == Some(layer)) {
                changes.entry(child.id).or_default();
            }
        }
        (Op::SetCameraSolveLink { .. }, Op::SetCameraSolveLink { solve_link, .. }) => {
            for target in solve_link.iter() {
                changes.entry(*target).or_default();
            }
        }
        (Op::SetLayerMatte { matte, .. }, Op::SetLayerMatte { matte: old, .. }) => {
            for target in matte.iter().chain(old) {
                changes.entry(target.layer).or_default();
            }
        }
        (
            Op::SetSequenceClips { .. }
            | Op::SetLayerSpan { .. }
            | Op::SetCameraSolveLink { .. }
            | Op::SetLayerMatte { .. },
            _,
        ) => return None,
        _ => {}
    }
    changes.entry(layer).or_default();
    Some(())
}

fn latest(journal: &Journal, revision: u64, id: Uuid, doc: &Document) -> Option<Changes> {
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
    let mut artwork = BTreeSet::new();
    collect(
        op.bare(),
        inverse.bare(),
        id,
        doc,
        &mut changes,
        &mut artwork,
        &mut op.clip_changes(inverse),
    )?;
    if !artwork.is_empty() {
        for layer in &doc.comp(id)?.layers {
            if let crate::model::LayerKind::Sequence { clips } = &layer.kind {
                for (i, clip) in clips.iter().enumerate() {
                    if artwork
                        .contains(&clip.adjustment_coverage.unwrap_or_else(|| clip.source.id()))
                    {
                        changes.entry(layer.id).or_default().include_clip(i)?;
                    }
                }
            }
        }
    }
    Some(changes)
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
            Some(last) if last.checked_add(1) == Some(revision) => {
                latest(&journal, revision, comp, &snapshot)
            }
            _ => None,
        };
        Read {
            snapshot,
            revision,
            changes,
        }
    }
}
