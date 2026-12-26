use super::playback_picture::{notify, PlaybackPicture, Shown};
use super::*;
use crate::playback::{catch_up_due, CatchUp, MAX_LOOKAHEAD};
use lumit_render::{headless::PreparedFrame, vulkan_viewer::StagedFrame};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

struct Next {
    due: Instant,
    frame: u64,
    image: StagedFrame,
    prepared: PreparedFrame,
    tier: u32,
    preparing: bool,
}

struct Schedule {
    ready: Mutex<Option<VecDeque<Next>>>,
    wake: Condvar,
    held_up: AtomicBool,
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
            held_up: AtomicBool::new(false),
        });
        let queue = Arc::clone(&schedule);
        let (reply, receipt) = std::sync::mpsc::sync_channel(MAX_LOOKAHEAD);
        let task = std::thread::Builder::new()
            .name("lumit-present".into())
            .spawn(move || {
                let (mut earliest, mut catching_up) = (None, None);
                while let Some((post, due)) = queue.next(earliest) {
                    if !post.image.wait_for_viewer(Duration::from_millis(500), || {
                        !queue.ready.lock().is_ok_and(|ready| ready.is_some())
                    }) {
                        break;
                    }
                    let at = Instant::now();
                    if queue.held_up.swap(false, Ordering::Relaxed) {
                        catching_up = Some(CatchUp::START);
                    }
                    let paced = catch_up_due(catching_up, Some(due), at, period);
                    (catching_up, earliest) = (paced.0, Some(paced.1));
                    #[cfg(feature = "media")]
                    let audio = crate::audio::transport::playing_seconds(_comp);
                    #[cfg(not(feature = "media"))]
                    let audio = None;
                    match post.image.publish() {
                        Ok(handle) => notify(
                            &stream,
                            &post.prepared,
                            (view, post.tier),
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
                            paced: Some(paced),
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
        picture: &mut PlaybackPicture,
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
        let Some(image) = picture.staged.take() else {
            return false;
        };
        queue.push_back(Next {
            due,
            frame,
            image,
            prepared: picture.prepared.clone(),
            tier: picture.tier,
            preparing,
        });
        self.pending += 1;
        if queue.len() == 1 {
            self.schedule.wake.notify_one();
        }
        true
    }

    pub(super) fn catch_up(&self) {
        self.schedule.held_up.store(true, Ordering::Relaxed);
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
