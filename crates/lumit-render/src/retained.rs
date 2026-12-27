use crate::{planes, track};
use lumit_core::model::Document;
use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex};
use uuid::Uuid;

#[derive(Default)]
struct Readers {
    count: usize,
    closed: bool,
}

#[derive(Default)]
pub(crate) struct Reservations(Mutex<HashMap<Uuid, Readers>>);

pub(crate) static TRACKS: LazyLock<Reservations> = LazyLock::new(Reservations::default);
pub(crate) static PLANES: LazyLock<Reservations> = LazyLock::new(Reservations::default);

impl Reservations {
    fn acquire(&self, ids: Vec<Uuid>) -> Vec<Uuid> {
        let mut held = self.0.lock().unwrap_or_else(|e| e.into_inner());
        for id in &ids {
            held.entry(*id).or_default().count += 1;
        }
        ids
    }

    pub(crate) fn reopen(&self, ids: impl Iterator<Item = Uuid>) {
        let mut held = self.0.lock().unwrap_or_else(|e| e.into_inner());
        for id in ids {
            if let Some(readers) = held.get_mut(&id) {
                readers.closed = false;
            }
        }
    }

    pub(crate) fn close(
        &self,
        closing: impl Fn(&Uuid) -> bool,
        retain: impl FnOnce(&dyn Fn(&Uuid) -> bool),
    ) {
        let mut held = self.0.lock().unwrap_or_else(|e| e.into_inner());
        for (id, readers) in held.iter_mut() {
            readers.closed |= closing(id);
        }
        retain(&|id| !closing(id) || held.contains_key(id));
    }

    fn release(&self, ids: &[Uuid], retain: impl FnOnce(&dyn Fn(&Uuid) -> bool)) {
        let mut held = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let mut gone = HashSet::new();
        for id in ids {
            if let Some(readers) = held.get_mut(id) {
                readers.count -= 1;
                if readers.count == 0 {
                    if readers.closed {
                        gone.insert(*id);
                    }
                    held.remove(id);
                }
            }
        }
        if !gone.is_empty() {
            retain(&|id| !gone.contains(id));
        }
    }
}

#[must_use]
pub struct ExportAnalyses {
    tracks: Vec<Uuid>,
    planes: Vec<Uuid>,
}

impl ExportAnalyses {
    pub fn new(doc: &Document) -> Self {
        Self {
            tracks: TRACKS.acquire(track::owned_ids(doc)),
            planes: PLANES.acquire(planes::owned_ids(doc)),
        }
    }
}

impl Drop for ExportAnalyses {
    fn drop(&mut self) {
        TRACKS.release(&self.tracks, track::retain);
        PLANES.release(&self.planes, planes::retain);
    }
}
