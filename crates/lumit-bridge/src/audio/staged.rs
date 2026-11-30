use std::sync::{Arc, Mutex};

use lumit_core::model::Document;

static SEEN: Mutex<u64> = Mutex::new(0);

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
