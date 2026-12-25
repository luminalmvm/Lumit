use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use lumit_core::store::DocumentChange;
use uuid::Uuid;

use crate::api::project::ProjectReference;
use crate::api::state::{ScopedChange, STREAMS};

static ASKED: Mutex<Option<HashSet<Uuid>>> = Mutex::new(None);

pub(crate) fn changed(project: Uuid, change: &DocumentChange) {
    let mut ids = lumit_render::sent::introduced(&change.op);
    if ids.is_empty() {
        return;
    }
    let Ok(mut asked) = ASKED.lock() else {
        return;
    };
    let asked = asked.get_or_insert_default();
    ids.retain(|id| asked.insert(*id));
    if ids.is_empty() {
        return;
    }
    let doc = Arc::clone(&change.doc);
    let _ = std::thread::Builder::new()
        .name("lumit-analyses-read".into())
        .spawn(move || {
            if lumit_render::sent::read(&doc, &ids) {
                drawn_again(project);
            }
        });
}

fn drawn_again(project: Uuid) {
    let change = ScopedChange {
        project: ProjectReference::new(project),
        item: None,
        layer: None,
        items: false,
        touched: None,
        local: false,
        converted: None,
        autosave_failed: crate::autosave::unwritten(project),
    };
    if let Some(stream) = STREAMS.read().ok().and_then(|s| s.get(&project).cloned()) {
        _ = stream.add(change);
    }
}
