use super::PendingEdit;
use crate::model::{Document, LayerKind, ProjectItem};
use crate::ops::Op;
use crate::store::timeline::Change;
use crate::time::Rational;
use std::collections::BTreeMap;
use uuid::Uuid;

type Span = (Rational, Rational);
type Scope = (Uuid, Option<Uuid>);

pub struct Affected {
    pub composition: Uuid,
    pub layer: Option<Uuid>,
    pub before: Option<Span>,
    pub after: Option<Span>,
    pub splice: Option<Change>,
    pub structural: bool,
}

#[derive(Default)]
struct Damage {
    structural: bool,
    full: bool,
    splice: Option<Change>,
}

impl Damage {
    fn include(&mut self, next: Change) {
        if self.full {
            return;
        }
        let held = self.splice.get_or_insert_with(Change::default);
        if held.append(next).is_none() {
            self.full = true;
        }
    }
}

fn collect(op: &Op, targets: &mut BTreeMap<Scope, Damage>) {
    match op {
        Op::Batch { ops } => {
            for op in ops {
                collect(op, targets);
            }
        }
        Op::AddItem { item, .. } => {
            if let ProjectItem::Composition(c) = item.as_ref() {
                targets.entry((c.id, None)).or_default().structural = true;
            }
        }
        Op::RemoveItem { id } => {
            targets.entry((*id, None)).or_default().structural = true;
        }
        Op::AddLayer { comp, layer, .. } => {
            targets
                .entry((*comp, Some(layer.id)))
                .or_default()
                .structural = true;
        }
        Op::RemoveLayer { comp, layer }
        | Op::ReorderLayer { comp, layer, .. }
        | Op::SetLayerKind { comp, layer, .. } => {
            targets.entry((*comp, Some(*layer))).or_default().structural = true;
        }
        Op::SpliceSequence { comp, layer, edit } => {
            targets
                .entry((*comp, Some(*layer)))
                .or_default()
                .include(Change {
                    start: edit.start(),
                    removed: edit.removed(),
                    inserted: edit.inserted(),
                });
        }
        _ => {
            if let (Some(comp), layer, _) = op.scope() {
                let change = targets.entry((comp, layer)).or_default();
                if !matches!(op, Op::SetLayerSpan { .. }) {
                    change.full = true;
                }
            }
        }
    }
}

fn span(doc: &Document, (comp, layer): Scope, window: Option<(usize, usize)>) -> Option<Span> {
    let source = doc.comp(comp)?;
    let Some(id) = layer else {
        return Some((Rational::ZERO, source.duration.0));
    };
    let layer = source.layers.iter().find(|l| l.id == id)?;
    if let (Some((first, count)), LayerKind::Sequence { clips }) = (window, &layer.kind) {
        if count == 0 {
            return None;
        }
        if let Some(changed) = first
            .checked_add(count)
            .and_then(|end| clips.get(first..end))
        {
            if let Some((a, b)) = crate::sequence::clips_span(changed) {
                let offset = layer.start_offset.0;
                if let (Ok(start), Ok(end)) = (offset.checked_add(a), offset.checked_add(b)) {
                    return Some((start, end));
                }
            }
        }
    }
    Some((layer.in_point.0, layer.out_point.0))
}

impl PendingEdit {
    pub fn affected(&self) -> Vec<Affected> {
        let mut rows = BTreeMap::new();
        for (op, _) in &self.changes {
            collect(op, &mut rows);
        }
        let offset = |doc: &Document, comp, layer| {
            doc.comp(comp)?
                .layers
                .iter()
                .find(|l| l.id == layer)
                .map(|l| l.start_offset)
        };
        rows.into_iter()
            .filter_map(|(scope @ (composition, layer), damage)| {
                let full = damage.full
                    || damage.structural
                    || layer.is_some_and(|id| {
                        offset(&self.base, composition, id) != offset(&self.view, composition, id)
                    });
                let splice = damage.splice.filter(|_| !full);
                let before = span(
                    &self.base,
                    scope,
                    splice.as_ref().map(|r| (r.start, r.removed)),
                );
                let after = span(
                    &self.view,
                    scope,
                    splice.as_ref().map(|r| (r.start, r.inserted)),
                );
                (before.is_some() || after.is_some()).then_some(Affected {
                    composition,
                    layer,
                    before,
                    after,
                    splice,
                    structural: damage.structural,
                })
            })
            .collect()
    }
}
