use super::*;
use lumit_cache::disk::codec::{Blocks, Miss, Pixels};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};

pub(super) struct Readers {
    tx: SyncSender<Request>,
    ready: Receiver<Completion>,
    epoch: Arc<AtomicU64>,
}

struct Request {
    epoch: u64,
    root: Arc<PathBuf>,
    hash: u128,
    bgra: bool,
}

struct Completion {
    epoch: u64,
    hash: u128,
    result: Result<Pixels, Miss>,
}

impl Readers {
    pub(super) fn start(ledger: &Arc<lumit_budget::Ledger>) -> Self {
        let (tx, work) = sync_channel::<Request>(MAX_PENDING_READS);
        let (complete, ready) = sync_channel(2);
        let epoch = Arc::new(AtomicU64::new(0));
        let queue = Arc::new(Mutex::new(work));
        for i in 0..2 {
            let complete = complete.clone();
            let generation = epoch.clone();
            let source = queue.clone();
            let mut blocks = Blocks::new(Arc::clone(ledger));
            let _ = std::thread::Builder::new()
                .name(format!("lumit-cache-read-{i}"))
                .spawn(move || {
                    while let Some(job) = source.lock().ok().and_then(|queue| queue.recv().ok()) {
                        if job.epoch != generation.load(Ordering::Acquire) {
                            continue;
                        }
                        let read = crate::profile::viewer::Transfer::start();
                        let result = blocks.read_preview(
                            &job.root,
                            job.hash,
                            job.bgra,
                            cfg!(all(
                                feature = "desktop-vulkan",
                                any(windows, target_os = "linux")
                            )),
                        );
                        if let Ok(frame) = &result {
                            read.record("disk_read", frame.bytes.len() as u64, 0);
                        }
                        if job.epoch == generation.load(Ordering::Acquire)
                            && complete
                                .send(Completion {
                                    epoch: job.epoch,
                                    hash: job.hash,
                                    result,
                                })
                                .is_err()
                        {
                            break;
                        }
                    }
                });
        }
        Self { tx, ready, epoch }
    }

    pub(super) fn cancel(&self) {
        self.epoch.fetch_add(1, Ordering::AcqRel);
        while self.ready.try_recv().is_ok() {}
    }

    pub(super) fn request(&self, root: &Arc<PathBuf>, hash: u128, bgra: bool) -> bool {
        self.tx
            .try_send(Request {
                root: Arc::clone(root),
                epoch: self.epoch.load(Ordering::Acquire),
                hash,
                bgra,
            })
            .is_ok()
    }

    pub(super) fn poll(&self) -> Option<(u128, Result<Pixels, Miss>)> {
        while let Ok(item) = self.ready.try_recv() {
            if item.epoch == self.epoch.load(Ordering::Acquire) {
                return Some((item.hash, item.result));
            }
        }
        None
    }
}

impl Drop for Readers {
    fn drop(&mut self) {
        self.cancel();
    }
}
