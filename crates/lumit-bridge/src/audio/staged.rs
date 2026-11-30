use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use lumit_core::model::Document;
use lumit_core::store::DocumentStore;

static SEEN: Mutex<u64> = Mutex::new(0);
static QUEUED: AtomicBool = AtomicBool::new(false);

pub(crate) fn staged(doc: &Arc<Document>, seq: u64) {
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if *seen >= seq {
        return;
    }
    *seen = seq;
    super::revised(doc);
}

pub(crate) fn ended(doc: &Arc<Document>, seq: u64) {
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    *seen = (*seen).max(seq);
    super::revised(doc);
}

pub(crate) fn follow(store: &Arc<DocumentStore>) {
    if store.stage_holds_sound() {
        return;
    }
    if let Some((doc, seq)) = store.staged(false) {
        staged(&doc, seq);
        return;
    }
    if QUEUED.swap(true, Ordering::AcqRel) {
        return;
    }
    let store = Arc::clone(store);
    super::engine::spawn(move || {
        QUEUED.store(false, Ordering::Release);
        if let Some((doc, seq)) = store.staged(true).filter(|_| !store.stage_holds_sound()) {
            staged(&doc, seq);
        }
    });
}
