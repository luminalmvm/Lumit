use crate::draw::{CompLayerDraw, DrawSource};
use lumit_core::model::{Composition, Document};
use lumit_core::same_read::SameReads;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::{Arc, Weak};
use uuid::Uuid;

const DOCUMENTS: usize = 4;

type Marks = RefCell<HashMap<Uuid, Vec<u8>>>;

pub(crate) struct Known {
    reads: SameReads,
    marks: Marks,
}

thread_local! {
    static KNOWN: RefCell<VecDeque<(Weak<Document>, Rc<Known>)>> = const { RefCell::new(VecDeque::new()) };
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Reads {
    pub source: bool,
    pub placed: bool,
}

pub(crate) fn known(doc: &Arc<Document>) -> Option<Rc<Known>> {
    if !lumit_gpu::same_read::wanted() {
        return None;
    }
    let known = KNOWN.with_borrow_mut(|held| {
        let same =
            |(d, _): &&(Weak<Document>, Rc<Known>)| std::ptr::eq(d.as_ptr(), Arc::as_ptr(doc));
        if let Some((_, known)) = held.iter().find(same) {
            return Rc::clone(known);
        }
        let known = Rc::new(Known::of(doc));
        held.truncate(DOCUMENTS - 1);
        held.push_front((Arc::downgrade(doc), Rc::clone(&known)));
        known
    });
    (!known.reads.is_empty()).then_some(known)
}

pub(crate) fn whole(doc: &Arc<Document>, comp: Uuid) -> Reads {
    let on = known(doc).is_some_and(|known| known.reads.comps.contains(&comp));
    Reads {
        source: on,
        placed: on,
    }
}

impl Known {
    fn of(doc: &Document) -> Self {
        Self {
            reads: SameReads::of(doc),
            marks: Marks::default(),
        }
    }

    pub(crate) fn name(&self, doc: &Document, comp: &Composition, key: u128) -> u128 {
        let mut marks = self.marks.borrow_mut();
        let mark = marks.entry(comp.id).or_insert_with(|| {
            let reached = self.reads.reached_from(doc, comp.id);
            reached.iter().flat_map(|id| *id.as_bytes()).collect()
        });
        if mark.is_empty() {
            return key;
        }
        crate::cache::folded(b"same-read/", key, mark)
    }

    pub(crate) fn stamp(&self, draws: &mut [CompLayerDraw], comp: Uuid) {
        let whole = self.reads.comps.contains(&comp);
        self.mark(draws, whole);
    }

    fn mark(&self, draws: &mut [CompLayerDraw], whole: bool) {
        for d in draws {
            d.reads.source |= whole || self.reads.sources.contains(&d.layer);
            d.reads.placed |= whole || self.reads.placements.contains(&d.layer);
            if let DrawSource::Nested { draws, .. } = &mut d.source {
                self.mark(draws, false);
            }
        }
    }
}
