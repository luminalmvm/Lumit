use lumit_cache::{ByteLru, ByteSized};
use lumit_media::{sequence::MediaSource, MediaError};
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{Condvar, Mutex, PoisonError},
    time::{Duration, SystemTime},
};

pub(super) type Stamp = (u64, SystemTime);

#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct File {
    pub path: PathBuf,
    artboard: u32,
    pub stamp: Stamp,
}

struct State<T> {
    loaded: ByteLru<File, T>,
    reading: HashSet<File>,
}

pub(super) struct Cache<T> {
    state: Mutex<State<T>>,
    changed: Condvar,
}

struct Reading<'a, T> {
    cache: &'a Cache<T>,
    file: File,
}

impl<T> Drop for Reading<'_, T> {
    fn drop(&mut self) {
        self.cache
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .reading
            .remove(&self.file);
        self.cache.changed.notify_all();
    }
}

impl<T: Clone + ByteSized> Cache<T> {
    pub(super) fn new(bytes: usize) -> Self {
        Self {
            state: Mutex::new(State {
                loaded: ByteLru::new(bytes),
                reading: HashSet::new(),
            }),
            changed: Condvar::new(),
        }
    }

    pub(super) fn get(
        &self,
        src: &MediaSource,
        stamp: Stamp,
        stop: impl Fn() -> bool,
        read: impl FnOnce(&File) -> Result<T, MediaError>,
    ) -> Result<T, MediaError> {
        let file = File {
            path: src.path.clone(),
            artboard: src.source_layer.map_or(0, |l| l.artboard),
            stamp,
        };
        let pending = loop {
            if stop() {
                return Err(MediaError::Interrupted);
            }
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(ready) = state.loaded.get(&file) {
                return Ok(ready.clone());
            }
            if state.reading.insert(file.clone()) {
                break Reading { cache: self, file };
            }
            drop(
                self.changed
                    .wait_timeout(state, Duration::from_millis(25))
                    .unwrap_or_else(PoisonError::into_inner),
            );
        };
        let value = read(&pending.file)?;
        if src.refresh_stamp() == Some(stamp) {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .loaded
                .insert(pending.file.clone(), value.clone());
        }
        Ok(value)
    }
}
