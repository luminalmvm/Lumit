use crate::api::footage::analysis::BridgeAnalysisStatus as Status;
use crate::color_index::native::Decoder;
use crate::timeline_cache::Generation;
use futures_channel::oneshot;
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lane {
    Sound,
    Picture,
}

type Run = Box<dyn FnOnce(&mut Decoder) + Send>;

struct Job {
    background: bool,
    epoch: Generation,
    run: Run,
}

const LIMIT: usize = 32;

#[derive(Default)]
struct Queue {
    pending: Mutex<VecDeque<Job>>,
    ready: Condvar,
}

impl Queue {
    fn open(lane: Lane) -> Option<Arc<Self>> {
        let queue = Arc::new(Self::default());
        let (name, count) = match lane {
            Lane::Sound => ("sound analysis", 2),
            Lane::Picture => ("frame colours", 1),
        };
        let mut started = false;
        for _ in 0..count {
            let client = Arc::clone(&queue);
            started |= std::thread::Builder::new()
                .name(name.into())
                .spawn(move || client.work())
                .is_ok();
        }
        started.then_some(queue)
    }

    fn work(&self) {
        let mut colours = Decoder::default();
        loop {
            let mut queue = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
            if queue.is_empty() {
                let (waiting, out) = self
                    .ready
                    .wait_timeout(queue, Duration::from_secs(8))
                    .unwrap_or_else(PoisonError::into_inner);
                queue = waiting;
                if out.timed_out() {
                    drop(queue);
                    colours = Decoder::default();
                    continue;
                }
            }
            let job = queue.pop_front();
            drop(queue);
            if let Some(job) = job.filter(|job| job.epoch.valid()) {
                (job.run)(&mut colours);
            }
        }
    }

    fn submit(&self, job: Job) -> Result<(), Status> {
        let mut pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
        let mut displaced = None;
        if pending.len() >= LIMIT {
            if job.background || !pending.back().is_some_and(|job| job.background) {
                return Err(Status::Pending);
            }
            displaced = pending.pop_back();
        }
        if job.background {
            pending.push_back(job);
        } else {
            let at = pending.partition_point(|job| !job.background);
            pending.insert(at, job);
        }
        drop(pending);
        drop(displaced);
        self.ready.notify_one();
        Ok(())
    }
}

pub(crate) async fn request<T: Send + 'static>(
    lane: Lane,
    epoch: Generation,
    background: bool,
    read: impl FnOnce(&mut Decoder) -> Result<T, Status> + Send + 'static,
) -> Result<T, Status> {
    static SOUND: OnceLock<Option<Arc<Queue>>> = OnceLock::new();
    static PICTURE: OnceLock<Option<Arc<Queue>>> = OnceLock::new();
    if !epoch.valid() {
        return Err(Status::Retired);
    }
    let slot = match lane {
        Lane::Sound => &SOUND,
        Lane::Picture => &PICTURE,
    };
    let queue = slot
        .get_or_init(|| Queue::open(lane))
        .as_ref()
        .ok_or(Status::Failed)?;
    let (send, recv) = oneshot::channel();
    queue.submit(Job {
        background,
        epoch,
        run: Box::new(move |colours| {
            if !send.is_canceled() {
                let _ = send.send(read(colours));
            }
        }),
    })?;
    let result = recv.await;
    if !epoch.valid() {
        return Err(Status::Retired);
    }
    result.map_err(|_| Status::Pending)?
}
