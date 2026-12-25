use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use lumit_core::model::{Composition, Document};
use lumit_media::audio::SoundSource;
use uuid::Uuid;

type Comps = HashMap<Uuid, (Arc<HashSet<SoundSource>>, u64)>;

static LAST: Mutex<Option<(Weak<Document>, Comps)>> = Mutex::new(None);

pub(super) fn fingerprint(
    doc: &Arc<Document>,
    comp: &Composition,
    make: impl FnOnce() -> (u64, Option<HashSet<SoundSource>>),
) -> u64 {
    let own = doc.comp(comp.id);
    if own.is_none_or(|own| !std::ptr::eq(own, comp)) {
        return make().0;
    }
    let this = Arc::downgrade(doc);
    let last = || LAST.lock().unwrap_or_else(PoisonError::into_inner);
    let held = last()
        .as_ref()
        .filter(|(of, _)| of.ptr_eq(&this))
        .and_then(|(_, comps)| comps.get(&comp.id).cloned());
    if let Some((files, made)) = held {
        if files.iter().all(|f| SoundSource::file(&f.path) == *f) {
            return made;
        }
    }
    let (made, files) = make();
    let Some(files) = files.map(Arc::new) else {
        return made;
    };
    let mut last = last();
    match last.as_mut().filter(|(of, _)| of.ptr_eq(&this)) {
        Some((_, comps)) => {
            comps.insert(comp.id, (files, made));
        }
        None => *last = Some((this, HashMap::from([(comp.id, (files, made))]))),
    }
    made
}
