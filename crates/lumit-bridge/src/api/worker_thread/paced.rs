use super::playback_picture::{notify, Shown};
use super::*;
use lumit_render::{headless::PreparedFrame, vulkan_viewer::StagedFrame};
use std::sync::mpsc::{self, SyncSender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub(super) const CAPACITY: usize = 2;

struct Next {
    due: Instant,
    frame: u64,
    image: StagedFrame,
    prepared: PreparedFrame,
}

pub(super) struct Presenter {
    send: Option<SyncSender<Next>>,
    interrupt: SyncSender<()>,
    receipt: Receiver<Shown>,
    task: Option<JoinHandle<()>>,
    pending: usize,
}

impl Drop for Presenter {
    fn drop(&mut self) {
        let _ = self.interrupt.try_send(());
        self.send.take();
        if let Some(thread) = self.task.take() {
            let _ = thread.join();
        }
    }
}

impl Presenter {
    pub(super) fn start(
        view: u32,
        _comp: Uuid,
        stream: WorkerResponseStream,
        period: Duration,
    ) -> Option<Self> {
        let (send, next) = mpsc::sync_channel::<Next>(CAPACITY);
        let (reply, receipt) = mpsc::sync_channel(CAPACITY);
        let (interrupt, stop) = mpsc::sync_channel(1);
        let task = std::thread::Builder::new()
            .name("lumit-present".into())
            .spawn(move || {
                let mut earliest = None;
                while let Ok(post) = next.recv() {
                    let due = post.due.max(earliest.unwrap_or(post.due));
                    let wait = due.saturating_duration_since(Instant::now());
                    let margin = Duration::from_micros(500);
                    if wait > margin
                        && !matches!(
                            stop.recv_timeout(wait - margin),
                            Err(mpsc::RecvTimeoutError::Timeout)
                        )
                    {
                        break;
                    }
                    crate::turns::spin(due.saturating_duration_since(Instant::now()));
                    if stop.try_recv().is_ok() {
                        break;
                    }
                    let at = Instant::now();
                    earliest = Some(crate::playback::next_present_due(Some(due), at, period));
                    #[cfg(feature = "media")]
                    let audio = crate::audio::transport::playing_seconds(_comp);
                    #[cfg(not(feature = "media"))]
                    let audio = None;
                    match post.image.publish() {
                        Ok(handle) => notify(&stream, &post.prepared, view, post.frame, handle),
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
            send: Some(send),
            receipt,
            task: Some(task),
            interrupt,
            pending: 0,
        })
    }

    pub(super) fn arm(
        &mut self,
        due: Instant,
        frame: u64,
        prepared: &PreparedFrame,
        staged: &mut Option<StagedFrame>,
    ) -> bool {
        let Some(send) = &self.send else { return false };
        let Some(image) = staged.take() else {
            return false;
        };
        let post = Next {
            due,
            frame,
            image,
            prepared: prepared.clone(),
        };
        match send.try_send(post) {
            Ok(()) => {
                self.pending += 1;
                true
            }
            Err(mpsc::TrySendError::Full(post) | mpsc::TrySendError::Disconnected(post)) => {
                *staged = Some(post.image);
                false
            }
        }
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
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.pending = 0;
                None
            }
        }
    }
}
