use std::borrow::Borrow;
use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use uuid::Uuid;

use super::{CompJob, DecodePool};
use crate::prefetch::Prefetched;

pub(crate) type Key = (Uuid, usize, Option<u32>);

const NEAR: usize = 6;
const LONGEST: Duration = Duration::from_secs(1);
const TURN: Duration = Duration::from_millis(2);

pub(crate) struct Coming {
    done: Mutex<Receiver<Prefetched>>,
    lined_up: Mutex<HashMap<Uuid, VecDeque<Key>>>,
}

fn open<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Coming {
    pub(crate) fn new(done: Receiver<Prefetched>) -> Self {
        Self {
            done: Mutex::new(done),
            lined_up: Mutex::default(),
        }
    }

    pub(crate) fn line_up(&self, stream: Uuid, keys: &[Key]) {
        open(&self.lined_up).entry(stream).or_default().extend(keys);
    }

    pub(crate) fn settle(&self, stream: Uuid, key: Key) {
        if let Some(line) = open(&self.lined_up).get_mut(&stream) {
            if let Some(at) = line.iter().position(|k| *k == key) {
                line.remove(at);
            }
        }
    }

    pub(crate) fn close(&self, stream: Uuid) {
        open(&self.lined_up).remove(&stream);
    }

    pub(crate) fn close_all(&self) {
        open(&self.lined_up).clear();
    }

    fn near(&self, key: Key) -> bool {
        open(&self.lined_up)
            .values()
            .any(|line| line.iter().take(NEAR).any(|k| *k == key))
    }

    pub(crate) fn landed(&self) -> Option<Prefetched> {
        open(&self.done).try_recv().ok()
    }

    pub(crate) fn wait(&self, limit: Duration) -> Result<Prefetched, RecvTimeoutError> {
        open(&self.done).recv_timeout(limit)
    }
}

impl DecodePool {
    pub(crate) fn read_from(&mut self, coming: &Arc<Coming>) {
        self.coming = Some(Arc::downgrade(coming));
    }

    fn has(&self, (item, frame, width): Key) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if self.holds_planes(item, frame, width) {
            return true;
        }
        self.holds(item, frame, width)
    }

    pub(super) fn await_coming(&mut self, jobs: &[impl Borrow<CompJob>]) {
        let Some(coming) = self.coming.as_ref().and_then(std::sync::Weak::upgrade) else {
            return;
        };
        let mut owed: Vec<Key> = jobs
            .iter()
            .map(Borrow::borrow)
            .filter(|job| !job.slate && job.channels.is_none())
            .flat_map(|job| {
                let around = job.temporal.iter();
                let around = around.map(|&(_, frame)| (job.item, frame, job.neighbour_width()));
                std::iter::once(job.source_frame)
                    .chain(job.blend.map(|(next, _)| next))
                    .map(|frame| (job.item, frame, job.target_width))
                    .chain(around)
            })
            .collect();
        let since = web_time::Instant::now();
        loop {
            owed.retain(|key| !self.has(*key) && coming.near(*key));
            while let Some(done) = coming.landed() {
                self.file(done);
            }
            if owed.iter().all(|key| self.has(*key))
                || since.elapsed() > LONGEST
                || crate::cancel::requested()
            {
                return;
            }
            if let Ok(done) = coming.wait(TURN) {
                self.file(done);
            }
        }
    }

    pub(crate) fn file(&mut self, done: Prefetched) {
        self.preload(
            done.item,
            &done.source,
            done.frame,
            done.target_width,
            done.decoded,
        );
    }
}
