//! The decode-ahead threads (docs/impl/playback-scheduler.md §5: decode(N+k)
//! runs alongside evaluate/present, not before them).
//!
//! # In plain terms
//!
//! During playback the worker knows exactly which source frames the next few
//! renders will need, because the plan tells it. These threads decode them
//! EARLY, on their own decoders, and hand the pixels back. The worker files
//! them into the renderer's decoded-frame cache, so when the render arrives
//! its decode is a lookup. A read waits while a render is decoding for itself,
//! for up to two seconds, and a render waits for a read already lined up here
//! rather than decode the same frame twice.
//!
//! **One thread for each file being read**, as docs/05 §2 has it. There was
//! one thread for all of them, and a cut showed why that is not enough. Three
//! picture rows at 1080p60 kept it busy most of every frame just decoding, and
//! opening the next clip's file takes about as long as six frames last, so
//! each new file stalled the rows that were already playing behind it. With a
//! thread apiece, a file being opened holds up nothing but itself.
//!
//! Correctness is carried by the cache key, not by trust: a result is filed
//! under (item, source frame, decode width), the same key the render's own
//! decode would use, so the worst a late or wasted decode can do is warm the
//! cache with pixels nobody asks for. That is also why a stop or seek needs no
//! cancellation here: a result that arrives late is still correct, and filing
//! it is a favour to the next visit, never a hazard.
//!
//! Owned and called by the thread that renders. Each stream's own thread only
//! decodes.

use std::collections::HashMap;
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::Arc;
use uuid::Uuid;

use crate::decode::coming::{Coming, Key};
use crate::decode::on_card::{Card, Opened};
use crate::decode::MAX_OPEN_DECODERS;
use crate::headless::PrefetchWant;

/// How many frames' wants may wait on one stream. Playback posts a handful of
/// frames ahead, so this is room to spare. Past it a want is dropped and the
/// render decodes that frame itself.
const WAITING_PER_STREAM: usize = 16;

/// How many finished decodes may wait to be collected. Each is a whole
/// picture, so the bound is what stops a paused player from holding hundreds
/// of megabytes nobody will read. Past it a decode is dropped, as above.
const FINISHED_WAITING: usize = 32;

pub struct Prefetched {
    pub item: Uuid,
    /// The file it was read from and how, so a frame that lands after the
    /// item was pointed elsewhere or interpreted afresh is not filed.
    pub source: lumit_media::sequence::MediaSource,
    pub frame: usize,
    pub target_width: Option<u32>,
    /// The decode itself, handed on whole, so a float frame is filed as what
    /// it is rather than read as bytes.
    pub decoded: Decoded,
    pub held: Option<lumit_budget::Reservation>,
}

pub enum Decoded {
    Picture(lumit_media::decode::DecodedFrame),
    #[cfg(not(target_arch = "wasm32"))]
    Planes(crate::decode::ahead_planes::Planes),
}

impl From<lumit_media::decode::DecodedFrame> for Decoded {
    fn from(picture: lumit_media::decode::DecodedFrame) -> Self {
        Self::Picture(picture)
    }
}

impl Decoded {
    #[must_use]
    pub fn bytes(&self) -> usize {
        match self {
            Self::Picture(picture) => picture.rgba.len(),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Planes(planes) => planes.bytes(),
        }
    }
}

mod scrub;

static RENDERING: (std::sync::Mutex<usize>, std::sync::Condvar) =
    (std::sync::Mutex::new(0), std::sync::Condvar::new());

pub(crate) struct Decoding;

impl Decoding {
    pub(crate) fn begin() -> Self {
        if let Ok(mut n) = RENDERING.0.lock() {
            *n += 1;
        }
        Self
    }
}

impl Drop for Decoding {
    fn drop(&mut self) {
        if let Ok(mut n) = RENDERING.0.lock() {
            *n = n.saturating_sub(1);
        }
        RENDERING.1.notify_all();
    }
}

fn yield_to_render() {
    if let Ok(n) = RENDERING.0.lock() {
        let _ = RENDERING
            .1
            .wait_timeout_while(n, std::time::Duration::from_secs(2), |n| *n > 0);
    }
}

pub(crate) enum Job {
    Frame(Vec<PrefetchWant>, Option<Box<Opened>>),
    Scrub(Vec<PrefetchWant>),
}

struct Stream {
    tx: SyncSender<Job>,
    /// The frame count ([`Prefetcher::frame`]) this stream was last asked
    /// for, or will first be asked for when it was opened ahead of its clip.
    wanted: u64,
}

/// The renderer's handle on the decode-ahead threads: send wants, drain
/// finished decodes. Dropping it ends every thread.
///
/// **The streams are capped** at [`MAX_OPEN_DECODERS`], each being a thread
/// and an open decoder. When another is wanted past that, the one wanted
/// longest ago goes. One wanted for this frame or the last never goes, nor
/// one opened ahead whose clip has not started, so the count can pass the cap
/// for as long as that many files really are in use at once.
pub struct Prefetcher {
    streams: HashMap<Uuid, Stream>,
    /// Counts the frames asked for, which is the clock "lately" is read on.
    frame: u64,
    done_tx: SyncSender<Prefetched>,
    coming: Arc<Coming>,
    card: Card,
}

impl Default for Prefetcher {
    fn default() -> Self {
        let (done_tx, done_rx) = sync_channel(FINISHED_WAITING);
        Self {
            streams: HashMap::new(),
            frame: 0,
            done_tx,
            coming: Arc::new(Coming::new(done_rx)),
            card: Card::default(),
        }
    }
}

impl Prefetcher {
    /// Queue one coming frame's decodes. Never blocks. A want that cannot be
    /// queued is dropped, and playback decodes that frame inline, exactly as
    /// it did before there was any decode-ahead.
    pub fn request(&mut self, frame: Vec<PrefetchWant>) {
        self.request_from(frame, |_| None);
    }

    pub(crate) fn request_from(
        &mut self,
        frame: Vec<PrefetchWant>,
        lend: impl FnMut(&PrefetchWant) -> Option<Opened>,
    ) {
        self.frame += 1;
        self.send(frame, 0, lend);
    }

    pub(crate) fn use_card(&mut self, ctx: &lumit_gpu::GpuContext) {
        if self.card.follow(ctx) {
            self.streams.clear();
            self.coming.close_all();
        }
    }

    pub(crate) fn coming(&self) -> &Arc<Coming> {
        &self.coming
    }

    pub fn scrub(&mut self, lanes: Vec<(Uuid, Vec<PrefetchWant>)>) -> bool {
        self.frame += 1;
        let wanted = self.frame;
        let mut seen: Vec<Uuid> = Vec::new();
        let mut queued = true;
        for (item, lane) in lanes {
            let slot = seen.iter().filter(|i| **i == item).count() as u128;
            seen.push(item);
            let key = Uuid::from_u128(item.as_u128() ^ slot);
            queued &= self.post(key, wanted, Job::Scrub(lane));
        }
        queued
    }

    /// Queue decodes for clips that start `frames_ahead` frames from now
    /// ([`crate::headless::HeadlessRenderer::cut_wants`]). Their files are
    /// opened at once and kept until the clips have come and gone.
    pub fn request_ahead(&mut self, wants: Vec<PrefetchWant>, frames_ahead: u64) {
        self.send(wants, frames_ahead, |_| None);
    }

    pub fn drain(&self) -> Vec<Prefetched> {
        let mut out = Vec::new();
        while let Some(done) = self.coming.landed() {
            out.push(done);
        }
        out
    }

    pub fn wait(&self, limit: std::time::Duration) -> Option<Prefetched> {
        self.coming.wait(limit).ok()
    }

    #[must_use]
    pub fn open(&self) -> usize {
        self.streams.len()
    }

    fn send(
        &mut self,
        wants: Vec<PrefetchWant>,
        frames_ahead: u64,
        mut lend: impl FnMut(&PrefetchWant) -> Option<Opened>,
    ) {
        let wanted = self.frame + frames_ahead;
        // Grouped by file, in the order the files were first named, so one
        // message is everything this frame wants of one decoder.
        let mut groups: Vec<(Uuid, Vec<PrefetchWant>)> = Vec::new();
        for want in wants {
            match groups.iter_mut().find(|(item, _)| *item == want.item) {
                Some((_, group)) => group.push(want),
                None => groups.push((want.item, vec![want])),
            }
        }
        for (item, group) in groups {
            // The browser build can't start a thread, so no stream starts
            // below. The page decodes ahead instead.
            #[cfg(target_arch = "wasm32")]
            for want in &group {
                lumit_media::web::frames::ahead(&want.source, want.frame, want.target_width);
            }
            let cold = self
                .streams
                .get(&item)
                .is_none_or(|stream| stream.wanted + 1 < self.frame);
            let lent = group.first().filter(|_| cold).and_then(&mut lend);
            self.post(item, wanted, Job::Frame(group, lent.map(Box::new)));
        }
    }

    fn post(&mut self, key: Uuid, wanted: u64, job: Job) -> bool {
        if !self.streams.contains_key(&key) {
            self.make_room();
            let Some(tx) = spawn(self.done_tx.clone(), self.card.clone(), (key, &self.coming))
            else {
                return false;
            };
            self.streams.insert(key, Stream { tx, wanted });
        }
        let Some(stream) = self.streams.get_mut(&key) else {
            return false;
        };
        stream.wanted = stream.wanted.max(wanted);
        let keys: Vec<Key> = match &job {
            Job::Frame(wants, _) => wants.iter().map(key_of).collect(),
            Job::Scrub(_) => Vec::new(),
        };
        self.coming.line_up(key, &keys);
        let sent = stream.tx.try_send(job).is_ok();
        if !sent {
            keys.iter().for_each(|k| self.coming.settle(key, *k));
        }
        sent
    }

    /// Close the streams wanted longest ago until there is room under the
    /// cap, stopping at the first that is still in use. Dropping a stream's
    /// sender is what ends its thread.
    fn make_room(&mut self) {
        while self.streams.len() >= MAX_OPEN_DECODERS {
            // By id where two were last wanted together, so which one closes
            // never depends on the map's order.
            let oldest = self
                .streams
                .iter()
                .map(|(id, stream)| (stream.wanted, *id))
                .min();
            match oldest {
                Some((wanted, id)) if wanted + 1 < self.frame => {
                    self.streams.remove(&id);
                    self.coming.close(id);
                }
                _ => break,
            }
        }
    }
}

impl Drop for Prefetcher {
    fn drop(&mut self) {
        self.coming.close_all();
    }
}

fn key_of(want: &PrefetchWant) -> Key {
    (want.item, want.frame, want.target_width)
}

/// Start one stream's thread. `None` when the system will not give one, and
/// the frames it would have decoded are decoded by the render instead.
fn spawn(
    done: SyncSender<Prefetched>,
    card: Card,
    (stream, coming): (Uuid, &Arc<Coming>),
) -> Option<SyncSender<Job>> {
    let coming = Arc::clone(coming);
    let (tx, jobs) = sync_channel::<Job>(WAITING_PER_STREAM);
    std::thread::Builder::new()
        .name("lumit-decode-ahead".into())
        .spawn(move || {
            let settled = |key| coming.settle(stream, key);
            let mut reader = scrub::Reader::new(&done, card, &settled);
            run(&jobs, &mut reader);
        })
        .ok()
        .map(|_| tx)
}

/// One stream's thread: its own decoder, decoding what it is sent in the
/// order it arrives. Playback asks for frames in playing order, so the
/// decoder runs sequentially, the cheap direction. A want that fails to
/// decode is skipped: the render will try it inline and surface the error
/// through the path that already knows how. Ends when its sender is dropped.
fn run(jobs: &Receiver<Job>, reader: &mut scrub::Reader<'_>) {
    while let Ok(job) = jobs.recv() {
        match job {
            Job::Frame(frame, lent) => reader.frame(&frame, lent),
            Job::Scrub(list) => reader.scrub(list, jobs),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    /// A want for a file that is not there: the stream starts, fails to open
    /// it and waits for more, which is all these tests need of one.
    fn want(item: Uuid) -> PrefetchWant {
        PrefetchWant {
            item,
            source: lumit_media::sequence::MediaSource::file("not-on-disk.mp4"),
            frame: 0,
            target_width: None,
            planes: None,
        }
    }

    #[test]
    fn the_cap_closes_what_was_left_behind_and_keeps_what_is_coming() {
        let mut ahead = Prefetcher::default();
        let coming = Uuid::now_v7();
        ahead.request_ahead(vec![want(coming)], 3 * MAX_OPEN_DECODERS as u64);
        let first = Uuid::now_v7();
        ahead.request(vec![want(first)]);
        for _ in 0..2 * MAX_OPEN_DECODERS {
            ahead.request(vec![want(Uuid::now_v7())]);
        }
        assert_eq!(ahead.open(), MAX_OPEN_DECODERS, "the cap holds");
        assert!(!ahead.streams.contains_key(&first), "the oldest closed");
        assert!(
            ahead.streams.contains_key(&coming),
            "the next clip's file stayed"
        );

        let mut wide = Prefetcher::default();
        let frame: Vec<PrefetchWant> = (0..MAX_OPEN_DECODERS + 4)
            .map(|_| want(Uuid::now_v7()))
            .collect();
        wide.request(frame);
        assert_eq!(wide.open(), MAX_OPEN_DECODERS + 4);
    }
}
