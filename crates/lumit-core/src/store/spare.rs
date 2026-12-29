use crate::fx::catalogue::BUILTIN_DEFS;
use crate::model::Document;
use crate::ops::{apply, Op};
use std::collections::VecDeque;
use std::sync::Arc;

const SLOTS: usize = 4;
const MOST_REPLAYED: usize = 64;

#[derive(Default)]
pub(super) struct Spares {
    docs: VecDeque<(Option<Arc<Document>>, Op)>,
    effects_known: usize,
}

impl Spares {
    pub(super) fn take(&mut self, current: Arc<Document>) -> Arc<Document> {
        let newest = self.docs.back().and_then(|(doc, _)| doc.as_ref());
        if !newest.is_some_and(|doc| Arc::ptr_eq(doc, &current)) {
            self.docs.clear();
        }
        let spare = self.reuse();
        let effects_known = BUILTIN_DEFS.len();
        if effects_known != self.effects_known {
            self.effects_known = effects_known;
            self.docs.clear();
            return current;
        }
        spare.unwrap_or(current)
    }

    fn reuse(&mut self) -> Option<Arc<Document>> {
        let at = self
            .docs
            .iter_mut()
            .rposition(|(doc, _)| doc.as_mut().is_some_and(|doc| Arc::get_mut(doc).is_some()))?;
        let mut spare = self.docs.get_mut(at)?.0.take()?;
        let doc = Arc::get_mut(&mut spare)?;
        for (_, op) in self.docs.iter().skip(at + 1) {
            apply(doc, op).ok()?;
        }
        Some(spare)
    }

    pub(super) fn keep(&mut self, doc: &Arc<Document>, op: &Op) {
        if matches!(op, Op::Batch { ops } if ops.len() > MOST_REPLAYED) {
            self.docs.clear();
            return;
        }
        if self.docs.len() == SLOTS {
            self.docs.pop_front();
        }
        self.docs.push_back((Some(Arc::clone(doc)), op.clone()));
    }

    pub(super) fn clear(&mut self) {
        self.docs.clear();
    }
}
