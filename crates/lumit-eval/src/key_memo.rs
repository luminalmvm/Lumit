use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Arc;

use lumit_core::model::{Composition, Document};
use uuid::Uuid;

use crate::FrameKey;

type Memo = HashMap<(usize, Uuid, u64, u32), (Arc<Document>, Option<FrameKey>)>;

thread_local! {
    static MEMO: RefCell<Option<Memo>> = const { RefCell::new(None) };
    static CYCLES: Cell<u64> = const { Cell::new(0) };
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
    let hit = visited.contains(id);
    if hit {
        CYCLES.set(CYCLES.get().wrapping_add(1));
    }
    hit
}

pub(crate) fn memoised(
    doc: &Arc<Document>,
    comp: &Composition,
    t: f64,
    divisor: u32,
    make: impl FnOnce() -> Option<FrameKey>,
) -> Option<FrameKey> {
    if !doc.comp(comp.id).is_some_and(|own| std::ptr::eq(own, comp)) {
        return make();
    }
    let key = (Arc::as_ptr(doc) as usize, comp.id, t.to_bits(), divisor);
    let held = MEMO.with_borrow(|m| m.as_ref().map(|m| m.get(&key).map(|(_, k)| *k)));
    match held {
        None => make(),
        Some(Some(hit)) => hit,
        Some(None) => {
            let before = CYCLES.get();
            let made = make();
            if CYCLES.get() == before {
                MEMO.with_borrow_mut(|m| {
                    if let Some(m) = m.as_mut() {
                        m.insert(key, (Arc::clone(doc), made));
                    }
                });
            }
            made
        }
    }
}
