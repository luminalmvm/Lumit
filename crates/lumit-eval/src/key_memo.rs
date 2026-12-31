use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Arc;

use lumit_core::model::{Composition, Document};
use lumit_core::nesting::{self, MOST_NESTED};
use uuid::Uuid;

use crate::FrameKey;

type Memo = HashMap<(usize, Uuid, u64, u32, usize), (Arc<Document>, Option<FrameKey>, usize)>;

thread_local! {
    static MEMO: RefCell<Option<Memo>> = const { RefCell::new(None) };
    static CYCLES: Cell<u64> = const { Cell::new(0) };
    static DEEPEST: Cell<usize> = const { Cell::new(0) };
}

pub struct KeyMemo(bool);

impl KeyMemo {
    #[must_use]
    pub fn enter() -> Self {
        Self(MEMO.with_borrow_mut(|m| m.is_none() && m.replace(HashMap::new()).is_none()))
    }
}

impl Drop for KeyMemo {
    fn drop(&mut self) {
        if self.0 {
            MEMO.with_borrow_mut(|m| *m = None);
        }
    }
}

pub(crate) fn seen(visited: &[Uuid], id: &Uuid) -> bool {
    if visited.contains(id) {
        CYCLES.set(CYCLES.get().wrapping_add(1));
        return true;
    }
    let depth = nesting::depth(visited) + 1;
    DEEPEST.set(DEEPEST.get().max(depth));
    depth > MOST_NESTED
}

pub(crate) fn memoised(
    doc: &Arc<Document>,
    comp: &Composition,
    t: f64,
    divisor: u32,
    depth: usize,
    make: impl FnOnce() -> Option<FrameKey>,
) -> Option<FrameKey> {
    if !doc.comp(comp.id).is_some_and(|own| std::ptr::eq(own, comp)) {
        return make();
    }
    let key = |cut: usize| {
        let doc = Arc::as_ptr(doc) as usize;
        (doc, comp.id, t.to_bits(), divisor, cut)
    };
    let held = MEMO.with_borrow(|m| {
        m.as_ref().map(|m| {
            m.get(&key(0))
                .filter(|(_, _, below)| depth + below <= MOST_NESTED)
                .or_else(|| m.get(&key(depth)))
                .map(|(_, made, below)| (*made, *below))
        })
    });
    match held {
        None => make(),
        Some(Some((hit, below))) => {
            DEEPEST.set(DEEPEST.get().max(depth + below));
            hit
        }
        Some(None) => {
            let before = CYCLES.get();
            let above = DEEPEST.replace(depth);
            let made = make();
            let reached = DEEPEST.get();
            DEEPEST.set(reached.max(above));
            if CYCLES.get() == before {
                let cut = if reached > MOST_NESTED { depth } else { 0 };
                let below = reached.saturating_sub(depth);
                MEMO.with_borrow_mut(|m| {
                    if let Some(m) = m.as_mut() {
                        m.insert(key(cut), (Arc::clone(doc), made, below));
                    }
                });
            }
            made
        }
    }
}
