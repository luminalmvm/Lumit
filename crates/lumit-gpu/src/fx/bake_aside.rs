use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use super::lens_flare::{BakeJob, Baker};

pub type Bake<D> = Arc<dyn Fn() -> Option<D> + Send + Sync>;

const REFUSED_CAP: usize = 8;

pub(super) struct Aside<D> {
    pub(super) deferred: AtomicBool,
    baker: OnceLock<Option<Baker<Option<D>>>>,
    in_flight: Mutex<HashSet<u64>>,
    landed: Mutex<Vec<(u64, D)>>,
    refused: Mutex<Vec<u64>>,
    last_drawn: Mutex<Option<u64>>,
    pub(super) generation: AtomicU64,
    pub(super) substitutions: AtomicU64,
}

impl<D> Default for Aside<D> {
    fn default() -> Self {
        Self {
            deferred: AtomicBool::new(false),
            baker: OnceLock::new(),
            in_flight: Mutex::new(HashSet::new()),
            landed: Mutex::new(Vec::new()),
            refused: Mutex::new(Vec::new()),
            last_drawn: Mutex::new(None),
            generation: AtomicU64::new(0),
            substitutions: AtomicU64::new(0),
        }
    }
}

impl<D: Send + 'static> Aside<D> {
    pub(super) fn deferred(&self) -> bool {
        self.deferred.load(Ordering::Relaxed)
    }

    pub(super) fn refused(&self, key: u64) -> bool {
        self.refused.lock().is_ok_and(|r| r.contains(&key))
    }

    pub(super) fn drew(&self, key: u64) {
        if let Ok(mut held) = self.last_drawn.lock() {
            *held = Some(key);
        }
    }

    pub(super) fn stand_in(&self) -> Option<u64> {
        self.substitutions.fetch_add(1, Ordering::Relaxed);
        self.last_drawn.lock().ok().and_then(|held| *held)
    }

    pub(super) fn queued(&self, key: u64, bake: &Bake<D>, name: &str) -> bool {
        {
            let Ok(mut flight) = self.in_flight.lock() else {
                return false;
            };
            if !flight.insert(key) {
                return true;
            }
        }
        let queued = self
            .baker
            .get_or_init(|| Baker::start(name))
            .as_ref()
            .is_some_and(|baker| {
                baker
                    .jobs
                    .send(BakeJob {
                        key,
                        bake: {
                            let bake = Arc::clone(bake);
                            Arc::new(move || {
                                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| bake()))
                                    .ok()
                                    .flatten()
                            })
                        },
                    })
                    .is_ok()
            });
        if queued {
            self.generation.fetch_add(1, Ordering::Relaxed);
        } else if let Ok(mut flight) = self.in_flight.lock() {
            flight.remove(&key);
        }
        queued
    }

    fn poll_landed(&self) {
        let Some(baker) = self.baker.get().and_then(Option::as_ref) else {
            return;
        };
        let mut fresh: Vec<(u64, Option<Option<D>>)> = Vec::new();
        if let Ok(done) = baker.done.lock() {
            while let Ok(one) = done.try_recv() {
                fresh.push(one);
            }
        }
        for (key, data) in fresh {
            match data {
                Some(Some(data)) => {
                    if let Ok(mut landed) = self.landed.lock() {
                        landed.push((key, data));
                    }
                }
                Some(None) => {
                    if let Ok(mut refused) = self.refused.lock() {
                        if refused.len() >= REFUSED_CAP {
                            refused.remove(0);
                        }
                        refused.push(key);
                    }
                }
                None => {}
            }
            if let Ok(mut flight) = self.in_flight.lock() {
                flight.remove(&key);
            }
            self.generation.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub(super) fn take_landed(&self) -> Vec<(u64, D)> {
        self.poll_landed();
        match self.landed.lock() {
            Ok(mut landed) => landed.drain(..).collect(),
            Err(_) => Vec::new(),
        }
    }

    pub(super) fn pending(&self) -> bool {
        self.poll_landed();
        self.in_flight.lock().is_ok_and(|f| !f.is_empty())
    }

    pub(super) fn reset(&self) {
        if let Ok(mut landed) = self.landed.lock() {
            landed.clear();
        }
        if let Ok(mut refused) = self.refused.lock() {
            refused.clear();
        }
        if let Ok(mut last) = self.last_drawn.lock() {
            *last = None;
        }
        self.generation.store(0, Ordering::Relaxed);
        self.substitutions.store(0, Ordering::Relaxed);
        self.deferred.store(false, Ordering::Relaxed);
    }
}
