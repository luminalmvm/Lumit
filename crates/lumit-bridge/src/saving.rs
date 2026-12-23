use std::collections::HashSet;
use std::sync::{Condvar, Mutex, PoisonError};
use uuid::Uuid;

static SAVING: Mutex<Option<HashSet<Uuid>>> = Mutex::new(None);
static DONE: Condvar = Condvar::new();

pub(crate) struct Saving(Uuid);

pub(crate) fn hold(project: Uuid) -> Saving {
    let mut saving = SAVING.lock().unwrap_or_else(PoisonError::into_inner);
    while saving.as_ref().is_some_and(|ids| ids.contains(&project)) {
        saving = DONE.wait(saving).unwrap_or_else(PoisonError::into_inner);
    }
    saving.get_or_insert_with(HashSet::new).insert(project);
    Saving(project)
}

impl Drop for Saving {
    fn drop(&mut self) {
        let mut saving = SAVING.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(ids) = saving.as_mut() {
            ids.remove(&self.0);
        }
        drop(saving);
        DONE.notify_all();
    }
}
