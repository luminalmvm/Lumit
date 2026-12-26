use super::{ahead::Ahead, CompJob, Decoder, ReaderKey, Stream, VideoSources};
use lumit_budget::{Reservation, Tier};
use lumit_gpu::GpuContext;
use lumit_media::{decode::vulkan::DecodedPicture, MediaError};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::sync::Arc;
use std::time::Duration;

pub(super) struct Span {
    first: usize,
    frames: VecDeque<DecodedPicture>,
    held: Reservation,
}

impl Span {
    fn contains(&self, n: usize) -> bool {
        n.checked_sub(self.first)
            .is_some_and(|i| i < self.frames.len())
    }
    fn frame(&self, n: usize) -> Option<DecodedPicture> {
        self.frames.get(n.checked_sub(self.first)?).cloned()
    }
    fn retain(
        window: &mut Option<Self>,
        ctx: &GpuContext,
        n: usize,
        frame: &DecodedPicture,
        plan: Plan,
    ) {
        if plan.count == 0 {
            return;
        }
        if let Some(span) = window.as_mut() {
            if span.first.checked_add(span.frames.len()) == Some(n)
                && span.held.bytes() >= plan.bytes * plan.count as u64
            {
                while span.frames.len() >= plan.count {
                    span.frames.pop_front();
                    span.first += 1;
                }
                span.frames.push_back(frame.clone());
                return;
            }
        }
        *window = None;
        *window = ctx
            .ledger()
            .try_reserve(Tier::Vram, plan.bytes * plan.count as u64)
            .map(|held| Self {
                first: n,
                frames: VecDeque::from([frame.clone()]),
                held,
            });
    }
}

struct Window {
    first: usize,
    last: usize,
    held: Reservation,
}

impl Window {
    fn reserve(ctx: &GpuContext, n: usize, count: usize, bytes: u64) -> Option<Self> {
        if count == 0 {
            return None;
        }
        let first = n.saturating_sub(count - 1);
        let held = ctx
            .ledger()
            .try_reserve(Tier::Vram, bytes * (n - first + 1) as u64)?;
        Some(Self {
            first,
            last: n,
            held,
        })
    }

    fn decode(
        self,
        reader: &mut Decoder,
        cancelled: impl Fn() -> bool,
    ) -> Result<Span, MediaError> {
        let mut frames = VecDeque::with_capacity(self.last - self.first + 1);
        for i in self.first..=self.last {
            frames.push_back(reader.video.frame_until(i, &cancelled)?);
        }
        crate::profile::viewer::mark(
            "reverse_span",
            self.first as u64,
            self.last as u64,
            frames.len() as u64,
        );
        Ok(Span {
            first: self.first,
            frames,
            held: self.held,
        })
    }
}

type Reply = (Box<Decoder>, Option<Span>);

pub(super) struct Read {
    reader: Box<Decoder>,
    window: Window,
    cancelled: Arc<AtomicBool>,
    reply: SyncSender<Reply>,
}

impl Read {
    pub(super) fn run(mut self) {
        let frames = self
            .window
            .decode(&mut self.reader, || self.cancelled.load(Ordering::Relaxed))
            .ok();
        let _ = self.reply.send((self.reader, frames));
    }
}

pub(super) struct Waiting {
    range: std::ops::RangeInclusive<usize>,
    cancelled: Arc<AtomicBool>,
    replies: Receiver<Reply>,
}

impl Drop for Waiting {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

pub(super) enum Reader {
    Ready(Box<Decoder>),
    Pending(Waiting),
}

impl Reader {
    pub(super) fn waiting_for(&self, n: usize) -> Option<usize> {
        match self {
            Self::Pending(ticket) if ticket.range.contains(&n) => {
                Some(n - ticket.range.start() + 1)
            }
            _ => None,
        }
    }

    pub(super) fn idle(self) -> Option<Box<Decoder>> {
        match self {
            Self::Ready(d) => Some(d),
            Self::Pending(p) => p.replies.try_recv().ok().map(|r| r.0),
        }
    }
    pub(super) fn cancel(&self) {
        if let Self::Pending(p) = self {
            p.cancelled.store(true, Ordering::Relaxed);
        }
    }
    fn prepare(self, ahead: &Ahead, window: Window) -> Self {
        let Self::Ready(reader) = self else {
            return self;
        };
        let (reply, replies) = mpsc::sync_channel(1);
        let ticket = Waiting {
            range: window.first..=window.last,
            cancelled: Arc::new(AtomicBool::new(false)),
            replies,
        };
        let task = Read {
            reader,
            window,
            cancelled: ticket.cancelled.clone(),
            reply,
        };
        match ahead.reverse(task) {
            Some(task) => Self::Ready(task.reader),
            None => Self::Pending(ticket),
        }
    }
    fn acquire(&mut self, target: Option<usize>) -> Result<Option<Span>, MediaError> {
        let Self::Pending(p) = self else {
            return Ok(None);
        };
        if !target.is_some_and(|n| p.range.contains(&n)) {
            p.cancelled.store(true, Ordering::Relaxed)
        }
        loop {
            if crate::cancel::requested() {
                self.cancel();
                return Err(MediaError::Interrupted);
            }
            match p.replies.recv_timeout(Duration::from_millis(2)) {
                Ok((reader, frames)) => {
                    *self = Self::Ready(reader);
                    return Ok(frames);
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(MediaError::Ffmpeg("video reader stopped".into()))
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }
}

impl Stream {
    pub(super) fn rest(&mut self) {
        self.backwards = None;
        self.decoder = self
            .decoder
            .take()
            .and_then(Reader::idle)
            .map(Reader::Ready);
    }

    pub(super) fn frame(
        &mut self,
        ctx: &GpuContext,
        ahead: Option<&Ahead>,
        n: usize,
        plan: Option<Plan>,
    ) -> Result<DecodedPicture, MediaError> {
        let trim = ctx.vram_pressure().should_trim();
        let plan = plan.filter(|_| !trim);
        if !trim {
            if let Some(frame) = self.backwards.as_ref().and_then(|span| span.frame(n)) {
                if let Some(p) = plan {
                    self.start_return(ctx, ahead, n, p);
                }
                return Ok(frame);
            }
        }
        if !matches!(plan.map(|p| p.action), Some(Action::Keep | Action::Turn)) {
            self.backwards = None;
        }
        let Some(reader) = self.decoder.as_mut() else {
            return Err(MediaError::Interrupted);
        };
        let mut ready = reader
            .acquire((!trim).then_some(n))?
            .filter(|span| span.contains(n));
        let Reader::Ready(decoder) = reader else {
            return Err(MediaError::Interrupted);
        };
        if let Some(p) = plan {
            match p.action {
                Action::Keep => {
                    if let Some(first) = decoder.video.sequential_start(n) {
                        if n - first < p.count {
                            for index in first..n {
                                let picture =
                                    decoder.video.frame_until(index, crate::cancel::requested)?;
                                Span::retain(&mut self.backwards, ctx, index, &picture, p);
                            }
                        }
                    }
                    let frame = decoder.video.frame_until(n, crate::cancel::requested)?;
                    Span::retain(&mut self.backwards, ctx, n, &frame, p);
                    return Ok(frame);
                }
                Action::Turn => {
                    let frame = decoder.video.frame_until(n, crate::cancel::requested)?;
                    self.start_return(ctx, ahead, n, p);
                    return Ok(frame);
                }
                Action::Read(_) => {}
            }
        }
        if ready.is_none() {
            if let Some(window) = plan.and_then(|p| Window::reserve(ctx, n, p.count, p.bytes)) {
                ready = match window.decode(decoder, crate::cancel::requested) {
                    Err(MediaError::Interrupted) => return Err(MediaError::Interrupted),
                    result => result.ok(),
                };
            }
        }
        let Some(frame) = ready.as_ref().and_then(|span| span.frame(n)) else {
            return decoder.video.frame_until(n, crate::cancel::requested);
        };
        self.backwards = ready;
        if let Some(p) = plan {
            self.start_return(ctx, ahead, n, p);
        }
        Ok(frame)
    }

    fn read_before(
        &mut self,
        ctx: &GpuContext,
        ahead: Option<&Ahead>,
        last: usize,
        count: usize,
        bytes: u64,
    ) {
        if let (Some(ahead), Some(window)) = (ahead, Window::reserve(ctx, last, count, bytes)) {
            self.decoder = self
                .decoder
                .take()
                .map(|reader| reader.prepare(ahead, window));
        }
    }

    pub(super) fn start_return(
        &mut self,
        ctx: &GpuContext,
        ahead: Option<&Ahead>,
        n: usize,
        plan: Plan,
    ) {
        if !matches!(self.decoder, Some(Reader::Ready(_))) {
            return;
        }
        let next = match plan.action {
            Action::Read(next) => next,
            Action::Turn => Next::Earlier(plan.count),
            Action::Keep => return,
        };
        let (last, count) = match next {
            Next::Earlier(count) => {
                let first = self
                    .backwards
                    .as_ref()
                    .filter(|s| s.contains(n) || n > 0 && s.contains(n - 1))
                    .map_or(n, |s| s.first);
                let Some(last) = first.checked_sub(1) else {
                    return;
                };
                (last, count)
            }
            Next::AcrossCut(last, count) => (last, count),
            Next::End => return,
        };
        self.read_before(ctx, ahead, last, count, plan.bytes);
    }
}

#[derive(Default)]
pub(super) struct Forecast {
    requested: Option<u64>,
    #[cfg(test)]
    pictures: Vec<(uuid::Uuid, usize)>,
    hints: HashMap<ReaderKey, (uuid::Uuid, usize)>,
    previous: HashMap<ReaderKey, (uuid::Uuid, usize)>,
    pub(super) frames: HashMap<ReaderKey, Plan>,
}

impl Forecast {
    pub(super) fn expect_frame(&mut self, reader: ReaderKey, job: &CompJob, at: u64) {
        if self.requested.replace(at) != Some(at) {
            std::mem::swap(&mut self.previous, &mut self.hints);
            self.hints.clear();
            #[cfg(test)]
            self.pictures.clear();
        }
        #[cfg(test)]
        self.pictures
            .extend(super::temporal::frames(job).map(|frame| (job.item, frame)));
        self.hints.insert(reader, (job.item, job.source_frame));
    }
}

#[derive(Clone, Copy)]
enum Next {
    End,
    Earlier(usize),
    AcrossCut(usize, usize),
}

#[derive(Clone, Copy)]
enum Action {
    Keep,
    Turn,
    Read(Next),
}

#[derive(Clone, Copy)]
pub(super) struct Plan {
    count: usize,
    action: Action,
    bytes: u64,
}

fn frame_bytes(job: &CompJob, stream: Option<&Stream>) -> u64 {
    let pixels = u64::from(job.natural_w) * u64::from(job.natural_h);
    stream
        .map(|s| s.surface_bytes)
        .filter(|&n| n >= pixels)
        .unwrap_or_else(|| pixels.saturating_mul(8))
}

impl VideoSources {
    #[cfg(test)]
    pub(crate) fn expects_frame(&self, at: u64, item: uuid::Uuid, frame: usize) -> bool {
        self.forecast.requested == Some(at) && self.forecast.pictures.contains(&(item, frame))
    }

    pub(crate) fn reverse_plan<'a>(
        &mut self,
        ctx: &GpuContext,
        frame: u64,
        jobs: impl Iterator<Item = &'a CompJob>,
        length: impl Fn(uuid::Uuid, u64, usize) -> (usize, bool),
        plan: impl Fn(u64) -> Vec<CompJob>,
    ) {
        let forecast = &mut self.forecast;
        forecast.frames.clear();
        let Some(asked) = forecast.requested.take() else {
            return;
        };
        let reverse = asked < frame;
        let reach = asked.abs_diff(frame);
        if ctx.vram_pressure().should_trim() {
            return;
        }
        let mut visited = HashMap::<_, usize>::new();
        let mut bytes = 0u64;
        let streams = jobs
            .map(|job| {
                let visit = visited.entry(job.layer).or_default();
                let reader = (job.layer, *visit, false);
                *visit += 1;
                let stream = self.active.get(&reader).filter(|s| s.source == job.source);
                let size = frame_bytes(job, stream);
                bytes = bytes.saturating_add(size);
                (reader, job, stream, size)
            })
            .collect::<Vec<_>>();
        if bytes == 0 {
            return;
        }
        let budget = ctx.ledger().budget(Tier::Vram) / 8;
        let cap = (budget / bytes).min(32) as usize;
        if cap < 2 {
            return;
        }
        let mut targets = HashMap::new();
        for (reader, job, stream, bytes) in streams {
            if job.blend.is_some() || super::temporal::reads_window(job) || bytes == 0 {
                continue;
            }
            let n = job.source_frame;
            let last = stream.and_then(|s| s.last.as_ref()).map(|v| v.0);
            let held = stream
                .and_then(|s| s.backwards.as_ref())
                .filter(|span| span.contains(n));
            let scrub = reach == 0 && last.is_some_and(|prev| prev != n && prev.abs_diff(n) <= cap);
            if scrub && last.is_some_and(|prev| prev < n) {
                if held.is_none() {
                    forecast.frames.insert(
                        reader,
                        Plan {
                            count: cap,
                            action: Action::Keep,
                            bytes,
                        },
                    );
                }
                continue;
            }
            if held.is_some()
                && (!scrub
                    || !matches!(
                        stream.and_then(|s| s.decoder.as_ref()),
                        Some(Reader::Ready(_))
                    ))
            {
                continue;
            }
            let upcoming = |hints: &HashMap<ReaderKey, (uuid::Uuid, usize)>| {
                let &(item, next) = hints.get(&reader)?;
                (item == job.item && next.abs_diff(n) <= cap).then_some(next)
            };
            let hint = upcoming(&forecast.hints);
            let previous = upcoming(&forecast.previous);
            let turning = hint.filter(|&next| {
                if next.abs_diff(n) as u64 > reach || reach < 2 {
                    return false;
                }
                if last == Some(n) {
                    return next < n;
                }
                last.is_some_and(|prev| prev.checked_add(1) == Some(n))
                    && previous.is_some_and(|prior| prior.checked_sub(1) == Some(next))
            });
            if let Some(next) = turning {
                let depart =
                    last == Some(n) || n.checked_sub(next).map(|d| d as u64) == Some(reach);
                forecast.frames.insert(
                    reader,
                    Plan {
                        action: if depart { Action::Turn } else { Action::Keep },
                        count: if depart { cap } else { cap.min(reach as usize) },
                        bytes,
                    },
                );
                continue;
            }
            let retreat = match last.filter(|&p| p.abs_diff(n) <= cap) {
                Some(prev) if prev != n => prev > n,
                _ => hint.map_or(reverse, |next| next < n),
            };
            if !retreat {
                continue;
            }
            let steady = hint.is_none_or(|next| n.abs_diff(next) as u64 == reach);
            let (count, next) = if (reverse && steady) || scrub {
                let waiting = stream
                    .and_then(|s| s.decoder.as_ref())
                    .and_then(|r| r.waiting_for(n));
                let batch = held
                    .map(|span| n - span.first + 1)
                    .or(waiting)
                    .unwrap_or(if scrub { cap } else { cap.min(16) });
                let (count, end) = length(job.layer, frame, batch);
                let adjacent = frame.checked_sub(count as u64).map_or(Next::End, |at| {
                    let (size, _) = length(job.layer, at, cap);
                    if !end {
                        return Next::Earlier(size);
                    }
                    let future = targets.entry(at).or_insert_with(|| plan(at));
                    future
                        .iter()
                        .filter(|job| job.layer == reader.0)
                        .nth(reader.1)
                        .filter(|target| target.source == job.source)
                        .or_else(|| future.iter().find(|target| target.source == job.source))
                        .map_or(Next::End, |target| {
                            Next::AcrossCut(target.source_frame, size)
                        })
                });
                (count, adjacent)
            } else {
                (cap, Next::Earlier(cap))
            };
            forecast.frames.insert(
                reader,
                Plan {
                    count,
                    action: Action::Read(next),
                    bytes,
                },
            );
        }
        if !forecast.frames.is_empty() && self.ahead.is_none() {
            if let Some(device) = &self.device {
                self.ahead = Ahead::start(device.clone(), self.open.clone())
            }
        }
    }
}
