use super::{Decoder, DecoderBudget, MediaDevice, MediaSource, ReaderKey};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex};

const SLOTS: usize = super::MAX_IDLE_STREAMS;

struct Ticket {
    reader: ReaderKey,
    source: MediaSource,
    frame: usize,
    at: u64,
    cut: bool,
    cancelled: AtomicBool,
}

impl Ticket {
    fn stopped(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    fn matches(&self, reader: ReaderKey, source: &MediaSource) -> bool {
        self.reader == reader && self.source == *source && !self.stopped()
    }
}

struct Request {
    ticket: Arc<Ticket>,
    decoder: Option<Box<Decoder>>,
}

impl Request {
    fn open(
        mut self,
        device: &MediaDevice,
        budget: &Arc<DecoderBudget>,
        cache: Option<&Path>,
    ) -> Self {
        let t = &self.ticket;
        crate::profile::viewer::mark(
            "reader_warm",
            t.frame as u64,
            u64::from(self.decoder.is_some()),
            t.at,
        );
        if self.decoder.is_none() && !t.stopped() {
            self.decoder = crate::media_index::load_until(&t.source, cache, || t.stopped())
                .ok()
                .filter(|_| !t.stopped())
                .and_then(|index| Decoder::open(device, budget, &t.source, index));
        }
        self
    }

    fn warm(mut self) -> Self {
        let t = &self.ticket;
        if let Some(decoder) = &mut self.decoder {
            if !matches!(
                decoder.video.frame_until(t.frame, || t.stopped()),
                Ok(_) | Err(lumit_media::MediaError::Interrupted)
            ) {
                self.decoder = None;
            }
        }
        crate::profile::viewer::mark(
            "reader_ready",
            t.frame as u64,
            u64::from(self.decoder.is_some()),
            u64::from(t.stopped()),
        );
        self
    }
}

enum Action {
    Warm(Request),
    Retire(Box<Decoder>),
    Reverse(super::reverse::Read),
}

pub(super) struct Ahead {
    now: u64,
    requests: SyncSender<Request>,
    gpu: SyncSender<Action>,
    completed: Receiver<Request>,
    waiting: VecDeque<Arc<Ticket>>,
    pending: Vec<Arc<Ticket>>,
    spares: Vec<(MediaSource, Box<Decoder>)>,
    ready: VecDeque<Request>,
}

impl Ahead {
    pub(super) fn start(device: MediaDevice, open: Arc<DecoderBudget>) -> Option<Self> {
        let index_cache = crate::media_index::cache_dir();
        let (requests, jobs) = mpsc::sync_channel::<Request>(SLOTS);
        let (gpu, actions) = mpsc::sync_channel(SLOTS + super::MAX_IDLE_STREAMS);
        let (done, completed) = mpsc::sync_channel(SLOTS);
        std::thread::Builder::new()
            .name("lumit-vulkan-ahead".into())
            .spawn(move || {
                for action in actions {
                    match action {
                        Action::Retire(reader) => drop(reader),
                        Action::Reverse(task) => task.run(),
                        Action::Warm(job) => {
                            if done.send(job.warm()).is_err() {
                                return;
                            }
                        }
                    }
                }
            })
            .ok()?;
        let jobs = Arc::new(Mutex::new(jobs));
        for i in 0..super::PARALLEL_OPENS {
            let jobs = jobs.clone();
            let gpu = gpu.clone();
            let device = device.clone();
            let open = open.clone();
            let index_cache = index_cache.clone();
            std::thread::Builder::new()
                .name(format!("lumit-vulkan-open-{i}"))
                .spawn(move || loop {
                    let task = match jobs.lock() {
                        Ok(queue) => queue.recv(),
                        Err(_) => return,
                    };
                    let Ok(job) = task else { return };
                    let opened = job.open(&device, &open, index_cache.as_deref());
                    if gpu.send(Action::Warm(opened)).is_err() {
                        break;
                    }
                })
                .ok()?;
        }
        Some(Self {
            now: 0,
            requests,
            gpu,
            completed,
            waiting: VecDeque::new(),
            pending: Vec::new(),
            spares: Vec::new(),
            ready: VecDeque::new(),
        })
    }

    pub(super) fn advance(&mut self, frame: u64) {
        let previous = std::mem::replace(&mut self.now, frame);
        self.collect();
        let missed = |t: &Ticket| {
            if t.cut {
                t.at < frame || frame < previous && t.at > previous
            } else if frame < previous {
                t.at > frame
            } else {
                t.at < frame
            }
        };
        self.waiting.retain(|ticket| !missed(ticket));
        for t in self.pending.iter().filter(|p| missed(p)) {
            t.cancelled.store(true, Ordering::Relaxed);
        }
        while let Some(i) = self.ready.iter().position(|p| missed(&p.ticket)) {
            if let Some(prepared) = self.ready.remove(i) {
                self.recycle(prepared);
            }
        }
    }

    pub(super) fn covers(&self, reader: ReaderKey, source: &MediaSource) -> bool {
        self.ready
            .iter()
            .map(|p| &p.ticket)
            .chain(&self.pending)
            .any(|t| (!t.cut || t.at == self.now) && t.matches(reader, source))
    }

    pub(super) fn reverse(&self, task: super::reverse::Read) -> Option<super::reverse::Read> {
        match self.gpu.try_send(Action::Reverse(task)) {
            Err(
                mpsc::TrySendError::Full(Action::Reverse(job))
                | mpsc::TrySendError::Disconnected(Action::Reverse(job)),
            ) => Some(job),
            _ => None,
        }
    }

    pub(super) fn retire(&self, decoder: Box<Decoder>) {
        let _ = self.gpu.try_send(Action::Retire(decoder));
    }

    fn collect(&mut self) {
        while let Ok(prepared) = self.completed.try_recv() {
            self.pending.retain(|p| !Arc::ptr_eq(p, &prepared.ticket));
            if !prepared.ticket.stopped() {
                self.ready.push_back(prepared);
            } else {
                self.recycle(prepared);
            }
        }
    }

    fn recycle(&mut self, prepared: Request) {
        if let Some(decoder) = prepared.decoder {
            if self
                .waiting
                .iter()
                .any(|ticket| ticket.source == prepared.ticket.source)
            {
                self.spares.push((prepared.ticket.source.clone(), decoder));
            } else {
                self.retire(decoder);
            }
        }
    }

    pub(super) fn reserved(&self) -> usize {
        self.pending.len() + self.ready.len()
    }

    pub(super) fn dispatch(&mut self, idle: &mut VecDeque<(ReaderKey, super::Stream)>) {
        while self.reserved() < SLOTS {
            let Some(ticket) = self.waiting.pop_front() else {
                break;
            };
            let spare = self
                .spares
                .iter()
                .position(|(source, _)| source == &ticket.source)
                .map(|i| self.spares.swap_remove(i).1)
                .or_else(|| {
                    idle.iter()
                        .position(|(_, stream)| stream.source == ticket.source)
                        .and_then(|i| idle.remove(i)?.1.decoder?.idle())
                });
            if self
                .requests
                .try_send(Request {
                    ticket: ticket.clone(),
                    decoder: spare,
                })
                .is_err()
            {
                self.waiting.push_front(ticket);
                break;
            }
            self.pending.push(ticket);
        }
        while let Some((_, spare)) = self.spares.pop() {
            self.retire(spare);
        }
    }

    pub(super) fn queue(
        &mut self,
        reader: ReaderKey,
        source: &MediaSource,
        frame: usize,
        at: u64,
        imminent: bool,
    ) -> bool {
        self.collect();
        let matches = |t: &Ticket| {
            t.matches(reader, source)
                && if imminent {
                    !t.cut || t.at <= at
                } else {
                    t.at == at && t.frame == frame
                }
        };
        if let Some(prepared) = self.ready.iter().find(|p| matches(&p.ticket)) {
            return prepared.decoder.is_some();
        }
        if self.pending.iter().any(|p| matches(p)) {
            return true;
        }
        if imminent {
            self.waiting.retain(|t| !matches(t));
            if self.reserved() >= SLOTS {
                let last = self
                    .ready
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| p.ticket.cut && p.ticket.at > at)
                    .max_by_key(|(_, p)| p.ticket.at)
                    .map(|(i, _)| i);
                if let Some(later) = last.and_then(|i| self.ready.remove(i)) {
                    self.waiting.push_front(later.ticket);
                    if let Some(decoder) = later.decoder {
                        self.retire(decoder);
                    }
                }
            }
        } else if self.waiting.len() >= crate::decode::MAX_OPEN_DECODERS
            || self.waiting.iter().any(|p| matches(p))
        {
            return true;
        }
        let ticket = Arc::new(Ticket {
            reader,
            source: source.clone(),
            frame,
            at,
            cut: !imminent,
            cancelled: AtomicBool::new(false),
        });
        if imminent {
            self.waiting.push_front(ticket);
            self.waiting.truncate(crate::decode::MAX_OPEN_DECODERS);
        } else {
            self.waiting.push_back(ticket);
        }
        true
    }

    pub(super) fn take(
        &mut self,
        reader: ReaderKey,
        source: &MediaSource,
        frame: usize,
        active: bool,
    ) -> Option<Box<Decoder>> {
        self.collect();
        let matches = |t: &Ticket| {
            t.matches(reader, source)
                && if t.cut {
                    t.at == self.now && t.frame == frame
                } else {
                    !active
                }
        };
        self.waiting.retain(|p| !matches(p));
        for ticket in self.pending.iter().filter(|p| matches(p)) {
            ticket.cancelled.store(true, Ordering::Relaxed);
        }
        self.ready
            .iter()
            .position(|p| matches(&p.ticket))
            .and_then(|i| self.ready.remove(i)?.decoder)
    }

    pub(super) fn clear(&mut self) {
        for ticket in &self.pending {
            ticket.cancelled.store(true, Ordering::Relaxed);
        }
        self.spares.clear();
        self.waiting.clear();
        self.ready.clear();
        self.collect();
    }
}

impl Drop for Ahead {
    fn drop(&mut self) {
        self.clear();
    }
}
