use super::playback_picture::{notify, Shown};
use super::*;
use crate::playback::MAX_LOOKAHEAD;
use lumit_render::{headless::PreparedFrame, vulkan_viewer::StagedFrame};
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

struct Next {
    due: Instant,
    frame: u64,
    image: StagedFrame,
    prepared: PreparedFrame,
    preparing: bool,
}

struct Schedule {
    ready: Mutex<Option<VecDeque<Next>>>,
    wake: Condvar,
}

impl Schedule {
    fn next(&self, earliest: Option<Instant>) -> Option<(Next, Instant)> {
        let mut guard = self.ready.lock().ok()?;
        loop {
            let Some(first) = guard.as_ref()?.front() else {
                guard = self.wake.wait(guard).ok()?;
                continue;
            };
            let due = earliest.map_or(first.due, |t| first.due.max(t));
            let wait = due.saturating_duration_since(Instant::now());
            let margin = Duration::from_micros(500);
            if wait > margin {
                guard = self.wake.wait_timeout(guard, wait - margin).ok()?.0;
                continue;
            }
            if wait.is_zero() {
                return Some((guard.as_mut()?.pop_front()?, due));
            }
            drop(guard);
            crate::turns::spin(wait);
            guard = self.ready.lock().ok()?;
        }
    }
}

pub(super) struct Presenter {
    schedule: Arc<Schedule>,
    receipt: Receiver<Shown>,
    task: Option<JoinHandle<()>>,
    pending: usize,
}

impl Drop for Presenter {
    fn drop(&mut self) {
        let queued = self.schedule.ready.lock().ok().and_then(|mut q| q.take());
        self.schedule.wake.notify_one();
        if let Some(thread) = self.task.take() {
            let _ = thread.join();
        }
        drop(queued);
    }
}

impl Presenter {
    pub(super) fn start(
        view: u32,
        _comp: Uuid,
        stream: WorkerResponseStream,
        period: Duration,
    ) -> Option<Self> {
        let schedule = Arc::new(Schedule {
            ready: Mutex::new(Some(VecDeque::with_capacity(MAX_LOOKAHEAD))),
            wake: Condvar::new(),
        });
        let queue = Arc::clone(&schedule);
        let (reply, receipt) = std::sync::mpsc::sync_channel(MAX_LOOKAHEAD);
        let task = std::thread::Builder::new()
            .name("lumit-present".into())
            .spawn(move || {
                let mut earliest = None;
                while let Some((post, due)) = queue.next(earliest) {
                    if !post.image.wait_for_viewer(Duration::from_millis(500), || {
                        !queue.ready.lock().is_ok_and(|ready| ready.is_some())
                    }) {
                        break;
                    }
                    let at = Instant::now();
                    earliest = Some(crate::playback::next_present_due(Some(due), at, period));
                    #[cfg(feature = "media")]
                    let audio = crate::audio::transport::playing_seconds(_comp);
                    #[cfg(not(feature = "media"))]
                    let audio = None;
                    match post.image.publish() {
                        Ok(handle) => notify(
                            &stream,
                            &post.prepared,
                            view,
                            post.frame,
                            handle,
                            post.preparing,
                        ),
                        Err(err) => note!("Shared-texture present failed, dropping frame: {err}"),
                    }
                    if reply
                        .try_send(Shown {
                            frame: post.frame,
                            at,
                            audio,
                            cost: at.elapsed().as_secs_f64(),
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .map_err(|err| note!("Could not start the presentation timer: {err}"))
            .ok()?;
        Some(Self {
            schedule,
            receipt,
            task: Some(task),
            pending: 0,
        })
    }

    pub(super) fn arm(
        &mut self,
        due: Instant,
        frame: u64,
        prepared: &PreparedFrame,
        staged: &mut Option<StagedFrame>,
        preparing: bool,
    ) -> bool {
        let Ok(mut guard) = self.schedule.ready.lock() else {
            return false;
        };
        let Some(queue) = guard.as_mut() else {
            return false;
        };
        if self.pending >= MAX_LOOKAHEAD {
            return false;
        }
        let Some(image) = staged.take() else {
            return false;
        };
        queue.push_back(Next {
            due,
            frame,
            image,
            prepared: prepared.clone(),
            preparing,
        });
        self.pending += 1;
        if queue.len() == 1 {
            self.schedule.wake.notify_one();
        }
        true
    }

    pub(super) fn revise(&mut self) -> usize {
        if let Ok(mut guard) = self.schedule.ready.lock() {
            if let Some(queue) = guard.as_mut() {
                let keep = usize::from(self.pending == queue.len() && self.pending > 0);
                let stale = queue.split_off(keep);
                self.pending -= stale.len();
                drop(guard);
                drop(stale);
            }
        }
        self.pending
    }

    pub(super) fn pending(&self) -> usize {
        self.pending
    }

    pub(super) fn receipt(&mut self) -> Option<Shown> {
        match self.receipt.try_recv() {
            Ok(shown) => {
                self.pending -= 1;
                Some(shown)
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.pending = 0;
                None
            }
        }
    }
}
