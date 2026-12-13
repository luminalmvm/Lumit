use lumit_core::model::Document;
use lumit_core::time::CompTime;
use lumit_eval::epoch::{Epoch, EpochToken};
use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Weak};
use uuid::Uuid;

struct Job {
    document: Arc<Document>,
    comp: Uuid,
    time: CompTime,
    epoch: EpochToken,
}

pub(super) struct GraphicsAhead {
    jobs: SyncSender<Job>,
    document: Weak<Document>,
    recent: VecDeque<(Uuid, CompTime)>,
    epoch: Epoch,
}

impl GraphicsAhead {
    pub(super) fn start() -> Option<Self> {
        let (jobs, queue) = mpsc::sync_channel::<Job>(1);
        std::thread::Builder::new()
            .name("lumit-graphics-ahead".into())
            .spawn(move || {
                while let Ok(job) = queue.recv() {
                    if job.epoch.cancelled() {
                        continue;
                    }
                    let Some(comp) = job.document.comp(job.comp) else {
                        continue;
                    };
                    let _stop = crate::cancel::Scope::new(job.epoch);
                    let time = job.time.0.to_f64();
                    let _ = crate::build::build_comp_draws_at(
                        &job.document,
                        comp,
                        time,
                        time,
                        &HashMap::new(),
                        &mut vec![job.comp],
                        None,
                        false,
                    );
                }
            })
            .ok()?;
        Some(Self {
            jobs,
            document: Weak::new(),
            recent: VecDeque::new(),
            epoch: Epoch::new(),
        })
    }

    pub(super) fn prepare(&mut self, doc: &Arc<Document>, comp: Uuid, time: CompTime) {
        if self.document.as_ptr() != Arc::as_ptr(doc) {
            self.epoch.bump();
            self.document = Arc::downgrade(doc);
            self.recent.clear();
        }
        if self.recent.contains(&(comp, time)) {
            return;
        }
        let job = Job {
            document: Arc::clone(doc),
            comp,
            time,
            epoch: self.epoch.token(),
        };
        if self.jobs.try_send(job).is_ok() {
            self.recent.push_front((comp, time));
            self.recent.truncate(32);
        }
    }
}

impl Drop for GraphicsAhead {
    fn drop(&mut self) {
        self.epoch.bump();
    }
}
