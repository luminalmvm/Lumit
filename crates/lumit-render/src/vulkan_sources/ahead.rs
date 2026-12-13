use super::{MediaDevice, MediaSource, ReaderKey, VulkanVideoDecoder};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::Arc;

const LIMIT: usize = 2;

struct Ticket {
    reader: ReaderKey,
    source: MediaSource,
    frame: usize,
    cancelled: AtomicBool,
}

impl Ticket {
    fn matches(&self, reader: ReaderKey, source: &MediaSource) -> bool {
        self.reader == reader && self.source == *source
    }
}

struct Prepared {
    ticket: Arc<Ticket>,
    decoder: Option<VulkanVideoDecoder>,
}

pub(super) struct Ahead {
    requests: SyncSender<Arc<Ticket>>,
    completed: Receiver<Prepared>,
    pending: Vec<Arc<Ticket>>,
    ready: VecDeque<Prepared>,
}

impl Ahead {
    pub(super) fn start(device: MediaDevice) -> Option<Self> {
        let index_cache = crate::media_index::cache_dir();
        let (requests, jobs) = mpsc::sync_channel::<Arc<Ticket>>(LIMIT);
        let (done, completed) = mpsc::sync_channel(LIMIT);
        std::thread::Builder::new()
            .name("lumit-vulkan-ahead".into())
            .spawn(move || {
                while let Ok(ticket) = jobs.recv() {
                    let stopped = || ticket.cancelled.load(Ordering::Relaxed);
                    let decoder = (!stopped())
                        .then(|| warm(&device, &ticket, index_cache.as_deref(), stopped))
                        .flatten();
                    if done.send(Prepared { ticket, decoder }).is_err() {
                        break;
                    }
                }
            })
            .ok()?;
        Some(Self {
            requests,
            completed,
            pending: Vec::new(),
            ready: VecDeque::new(),
        })
    }

    fn collect(&mut self) {
        while let Ok(prepared) = self.completed.try_recv() {
            self.pending.retain(|p| !Arc::ptr_eq(p, &prepared.ticket));
            if !prepared.ticket.cancelled.load(Ordering::Relaxed) {
                self.ready.push_front(prepared);
                self.ready.truncate(LIMIT);
            }
        }
    }

    pub(super) fn queue(&mut self, reader: ReaderKey, source: &MediaSource, frame: usize) -> bool {
        self.collect();
        if let Some(prepared) = self.ready.iter().find(|p| p.ticket.matches(reader, source)) {
            return prepared.decoder.is_some();
        }
        if self.pending.len() >= LIMIT || self.pending.iter().any(|p| p.matches(reader, source)) {
            return true;
        }
        let ticket = Arc::new(Ticket {
            reader,
            source: source.clone(),
            frame,
            cancelled: AtomicBool::new(false),
        });
        if self.requests.try_send(Arc::clone(&ticket)).is_err() {
            return false;
        }
        self.pending.push(ticket);
        true
    }

    pub(super) fn take(
        &mut self,
        reader: ReaderKey,
        source: &MediaSource,
    ) -> Option<Option<VulkanVideoDecoder>> {
        self.collect();
        if let Some(ticket) = self.pending.iter().find(|p| p.matches(reader, source)) {
            ticket.cancelled.store(true, Ordering::Relaxed);
        }
        let index = self
            .ready
            .iter()
            .position(|p| p.ticket.matches(reader, source))?;
        self.ready.remove(index).map(|p| p.decoder)
    }

    pub(super) fn clear(&mut self) {
        for ticket in &self.pending {
            ticket.cancelled.store(true, Ordering::Relaxed);
        }
        self.ready.clear();
        self.collect();
    }
}

impl Drop for Ahead {
    fn drop(&mut self) {
        self.clear();
    }
}

fn warm(
    device: &MediaDevice,
    ticket: &Ticket,
    index_cache: Option<&Path>,
    stopped: impl Fn() -> bool,
) -> Option<VulkanVideoDecoder> {
    let index =
        lumit_media::index::load_or_build_index_until(&ticket.source, index_cache, &stopped)
            .ok()?;
    if stopped() {
        return None;
    }
    let mut decoder = VulkanVideoDecoder::open(&ticket.source, index, &device.reference()).ok()?;
    decoder.frame_until(ticket.frame, stopped).ok()?;
    Some(decoder)
}
