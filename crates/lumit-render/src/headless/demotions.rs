use super::{DemotedFrame, FrameProvenance, HeadlessRenderer};
use lumit_gpu::{GpuError, MappedReadback, PendingReadback};

type Pixels = Result<Vec<u8>, GpuError>;

pub(super) struct Demotion {
    pub(super) key: u128,
    pub(super) bgra: bool,
    pub(super) cost_ms: u32,
    pub(super) provenance: FrameProvenance,
    pub(super) pending: PendingReadback,
    pub(super) backup: bool,
    #[cfg(windows)]
    pub(super) copying: Option<std::sync::mpsc::Receiver<Pixels>>,
    pub(super) room: Option<lumit_budget::Reservation>,
}

pub(super) const SHED_DEMOTIONS: usize = 28;

#[derive(Default)]
pub(super) struct Copies {
    #[cfg(windows)]
    worker: Option<(
        std::sync::mpsc::SyncSender<Job>,
        std::thread::JoinHandle<()>,
    )>,
}

#[cfg(windows)]
struct Job {
    pixels: MappedReadback,
    answer: std::sync::mpsc::SyncSender<Pixels>,
}

impl Copies {
    #[cfg(windows)]
    fn start(&mut self) {
        if self.worker.is_some() {
            return;
        }
        let (send, receive) =
            std::sync::mpsc::sync_channel::<Job>(super::MAX_DEMOTIONS_IN_FLIGHT + SHED_DEMOTIONS);
        if let Ok(worker) = std::thread::Builder::new()
            .name("lumit-viewer-readback".into())
            .spawn(move || {
                for Job { pixels, answer } in receive {
                    let _ = answer.send(pixels.copy());
                }
            })
        {
            self.worker = Some((send, worker));
        }
    }

    fn poll(&self, demotion: &mut Demotion) -> Option<Pixels> {
        #[cfg(windows)]
        if let Some((queue, _)) = &self.worker {
            use std::sync::mpsc::{sync_channel, TryRecvError, TrySendError};
            if let Some(copying) = &demotion.copying {
                return match copying.try_recv() {
                    Ok(pixels) => Some(pixels),
                    Err(TryRecvError::Empty) => None,
                    Err(TryRecvError::Disconnected) => {
                        Some(Err(GpuError::Readback("copy abandoned".into())))
                    }
                };
            }
            let pixels = match demotion.pending.take_mapped()? {
                Ok(pixels) => pixels,
                Err(error) => return Some(Err(error)),
            };
            let (answer, copying) = sync_channel(1);
            return match queue.try_send(Job { pixels, answer }) {
                Ok(()) => {
                    demotion.copying = Some(copying);
                    None
                }
                Err(TrySendError::Full(job) | TrySendError::Disconnected(job)) => {
                    Some(job.pixels.copy())
                }
            };
        }
        demotion
            .pending
            .take_mapped()
            .map(|pixels| pixels.and_then(MappedReadback::copy))
    }
}

impl Drop for Copies {
    fn drop(&mut self) {
        #[cfg(windows)]
        if let Some((queue, worker)) = self.worker.take() {
            drop(queue);
            let _ = worker.join();
        }
    }
}

impl HeadlessRenderer {
    pub fn copy_viewer_readbacks_in_background(&mut self) {
        #[cfg(windows)]
        self.demotion_copies.start();
    }

    pub fn poll_demotions(&mut self) -> Vec<DemotedFrame> {
        if self.demotions.is_empty() {
            return Vec::new();
        }
        self.gpu.reclaim();
        let mut done = Vec::new();
        let mut still_running = Vec::with_capacity(self.demotions.len());
        for mut demotion in std::mem::take(&mut self.demotions) {
            let (width, height) = demotion.pending.size();
            match self.demotion_copies.poll(&mut demotion) {
                None => still_running.push(demotion),
                Some(Ok(rgba)) => {
                    drop(demotion.room.take());
                    let read_again_on_leaving = self.gpu.unified_memory;
                    if demotion.backup && !read_again_on_leaving {
                        if let Some(held) =
                            self.frame_textures.peek_mut(&(demotion.key, demotion.bgra))
                        {
                            held.from_lower_tier = true;
                        }
                    }
                    done.push(DemotedFrame {
                        key: demotion.key,
                        width,
                        height,
                        rgba,
                        bgra: demotion.bgra,
                        cost_ms: demotion.cost_ms,
                        provenance: demotion.provenance,
                        still_on_card: demotion.backup,
                    });
                }
                Some(Err(_)) => self.demotions_failed += 1,
            }
        }
        self.demotions = still_running;
        done
    }
}
