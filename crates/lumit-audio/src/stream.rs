//! A file's sound held in blocks, a few of them at a time (docs/09-AUDIO.md
//! §2).
//!
//! # In plain terms
//!
//! Decoded sound is big: a minute of stereo is 23 MB, so the ten hours of
//! footage a long cut names would be 14 GB if every file were decoded whole.
//! So a file's sound is cut into two-second **blocks**, a block is decoded
//! when something is about to need it, and the blocks of every file share one
//! byte budget: when it is full the block that has gone longest unwanted is
//! dropped.
//!
//! Three kinds of caller read a [`Source`], and they differ in one thing,
//! which is whether they may wait:
//!
//! - **The audio callback** may not. It reads the blocks that are there
//!   ([`Source::read_runs`]) and is told how many frames were not, which it
//!   plays as silence. It takes no lock it could wait on, allocates nothing
//!   and never frees a block: a block is only ever dropped by the thread that
//!   decided to drop it.
//! - **The thread that fills ahead** ([`crate::plan::MixPlan::fill_step`])
//!   keeps the blocks around the playhead decoded, nearest first.
//! - **Everything else** (an export, a rack being baked, a scrub) asks for a
//!   stretch and waits for it ([`Source::read`]).
//!
//! A [`Source`] can also be a whole buffer already in memory, which is what a
//! baked rack's output is and what the tests mix. It reads the same way and
//! is never dropped.

pub mod checks;

use lumit_media::audio::AudioBuffer;
use lumit_media::audio::SoundReader;
use lumit_media::audio::SoundSource;
use parking_lot::{Mutex, RwLock};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock, Weak};

/// How long one block is, in seconds. Whole seconds, because a reader lands
/// on a whole second (see [`lumit_media::audio::AudioReader`]) and a block that starts on one is
/// decoded with no walk to it. Two of them is 768 KB at 48 kHz: small enough
/// that the budget is spent near the playhead, big enough that a playing clip
/// asks for a block every two seconds and not every few milliseconds.
pub const BLOCK_SECONDS: usize = 2;

/// What every file's decoded blocks may hold between them, by default: about
/// twenty-two minutes of sound.
pub const DEFAULT_BUDGET_BYTES: usize = 512 * 1024 * 1024;

/// Blocks to a table, and tables to a source: about 36 hours. A source's tables
/// are made as its blocks are first asked for, so a short file costs one.
const TABLE_BLOCKS: usize = 256;
const TABLES: usize = 256;

/// How many files are kept open for decoding at once. A row plays one file at
/// a time and a crossfade two, so this covers a handful of rows without
/// opening a file again for every block.
const OPEN_READERS: usize = 12;

const KEPT_SOURCES: usize = 1024;

/// One block of one file: interleaved stereo, as long as a block is except at
/// the end of the file, and empty past it.
pub struct Block {
    pub samples: Vec<f32>,
    /// Whether these are the very samples a decode of the whole file holds
    /// here, or the same sound a landing decoded (see [`SoundReader::read`]).
    pub exact: bool,
}

struct Slot {
    proof: OnceLock<Box<checks::Proof>>,
    held: RwLock<Option<Arc<Block>>>,
    /// The same answer as `held.is_some()`, readable without the lock.
    there: AtomicBool,
    /// Until when this block is wanted, on [`now`]'s clock.
    used: AtomicU64,
}

impl Slot {
    fn new() -> Self {
        Self {
            proof: OnceLock::new(),
            held: RwLock::new(None),
            there: AtomicBool::new(false),
            used: AtomicU64::new(0),
        }
    }
}

struct Pages {
    index: OnceLock<Option<std::path::PathBuf>>,
    pool: Weak<Pool>,
    id: u64,
    block_frames: usize,
    tables: [OnceLock<Box<[Slot]>>; TABLES],
    /// The file would not decode. It is silence, and nothing waits for it.
    failed: AtomicBool,
    /// The file's length in frames once a decode has found it, `u64::MAX`
    /// until then.
    total: AtomicU64,
}

impl Pages {
    /// The slot for `block` if its table has been made. Lock-free.
    fn slot(&self, block: usize) -> Option<&Slot> {
        self.tables
            .get(block / TABLE_BLOCKS)?
            .get()?
            .get(block % TABLE_BLOCKS)
    }

    /// The slot for `block`, its table made if this is the first ask. `None`
    /// past the last table.
    fn slot_made(&self, block: usize) -> Option<&Slot> {
        self.tables
            .get(block / TABLE_BLOCKS)?
            .get_or_init(|| (0..TABLE_BLOCKS).map(|_| Slot::new()).collect())
            .get(block % TABLE_BLOCKS)
    }

    fn total(&self) -> Option<usize> {
        let total = self.total.load(Ordering::Relaxed);
        (total != u64::MAX).then_some(total as usize)
    }

    /// Whether there is nothing to wait for at `block`: it is decoded, or it
    /// never will be.
    fn settled(&self, block: usize) -> bool {
        self.failed.load(Ordering::Relaxed)
            || block / TABLE_BLOCKS >= TABLES
            || self
                .total()
                .is_some_and(|total| block * self.block_frames >= total)
            || self
                .slot(block)
                .is_some_and(|s| s.there.load(Ordering::Relaxed))
    }
}

pub trait SampleStream: Send + Sync {
    fn read(&self, start: usize, frames: usize, exact: bool, cancel: &AtomicBool) -> Option<Block>;
}

enum Feed {
    Media(SoundSource),
    Mix(Box<dyn SampleStream>),
}

enum Kind {
    Whole(Arc<AudioBuffer>),
    Paged(Arc<Pages>, Feed),
}

pub struct Source {
    rate: u32,
    kind: Kind,
}

impl Source {
    #[must_use]
    pub fn whole(buffer: Arc<AudioBuffer>) -> Arc<Source> {
        Arc::new(Source {
            rate: buffer.rate,
            kind: Kind::Whole(buffer),
        })
    }

    fn try_again(&self) {
        let Kind::Paged(file, _) = &self.kind else {
            return;
        };
        if file.failed.swap(false, Ordering::Relaxed) && file.total() == Some(0) {
            file.total.store(u64::MAX, Ordering::Relaxed);
        }
    }

    #[must_use]
    pub fn rate(&self) -> u32 {
        self.rate
    }

    #[must_use]
    pub fn is_file(&self) -> bool {
        matches!(self.kind, Kind::Paged(_, Feed::Media(_)))
    }

    #[must_use]
    pub fn is_streaming(&self) -> bool {
        matches!(self.kind, Kind::Paged(..))
    }

    #[must_use]
    pub fn sound(&self) -> Option<&SoundSource> {
        match &self.kind {
            Kind::Paged(_, Feed::Media(sound)) => Some(sound),
            Kind::Paged(_, Feed::Mix(_)) => None,
            Kind::Whole(_) => None,
        }
    }

    /// The source's length in frames, where it is known without decoding: a
    /// buffer's always is, a file's once something has decoded to its end.
    #[must_use]
    pub fn frames(&self) -> Option<usize> {
        match &self.kind {
            Kind::Whole(buffer) => Some(buffer.samples.len() / 2),
            Kind::Paged(file, _) => file.total(),
        }
    }

    /// The source's length in frames, decoding the end of a file to find it.
    /// Waits. Nought for a file that will not decode.
    #[must_use]
    pub fn frames_exactly(&self) -> usize {
        if let Some(frames) = self.frames() {
            return frames;
        }
        let Kind::Paged(file, _) = &self.kind else {
            return 0;
        };
        let Some(pool) = file.pool.upgrade() else {
            return 0;
        };
        let Kind::Paged(_, Feed::Media(sound)) = &self.kind else {
            return 0;
        };
        let Some((generation, mut reader)) = pool.reader(file, sound, self.rate, 0, false) else {
            return 0;
        };
        let total = match reader.length() {
            Ok(total) => total,
            Err(_) => {
                file.failed.store(true, Ordering::Relaxed);
                0
            }
        };
        file.total.store(total, Ordering::Relaxed);
        pool.put_back(generation, file.id, reader);
        total as usize
    }

    /// **The callback's read.** Hands `f` each run of interleaved samples that
    /// is in memory inside `[start, start + frames)`, with how many frames
    /// into the stretch the run begins, and answers how many frames were due
    /// and not there. Never waits, allocates or frees.
    pub fn read_runs(
        &self,
        start: usize,
        frames: usize,
        mut f: impl FnMut(usize, &[f32]),
    ) -> usize {
        match &self.kind {
            Kind::Whole(buffer) => {
                let len = buffer.samples.len() & !1;
                let from = start.saturating_mul(2).min(len);
                let to = start.saturating_add(frames).saturating_mul(2).min(len);
                if to > from {
                    f(0, &buffer.samples[from..to]);
                }
                0
            }
            Kind::Paged(file, _) => {
                let end = match file.total() {
                    Some(total) => start.saturating_add(frames).min(total),
                    None => start.saturating_add(frames),
                };
                if file.failed.load(Ordering::Relaxed) || file.block_frames == 0 {
                    return 0;
                }
                let (mut at, mut missed) = (start, 0usize);
                while at < end {
                    let block = at / file.block_frames;
                    let within = at % file.block_frames;
                    let n = (file.block_frames - within).min(end - at);
                    if block / TABLE_BLOCKS >= TABLES {
                        break;
                    }
                    // `try_read` cannot wait. It misses only while a block is
                    // being put in or taken out, and a block being put in was
                    // not there a moment ago either.
                    let guard = file.slot(block).and_then(|s| s.held.try_read());
                    match guard.as_ref().and_then(|g| g.as_ref()) {
                        Some(held) => {
                            let len = held.samples.len() & !1;
                            let from = (within * 2).min(len);
                            let to = ((within + n) * 2).min(len);
                            if to > from {
                                f(at - start, &held.samples[from..to]);
                            }
                        }
                        None => missed += n,
                    }
                    at += n;
                }
                missed
            }
        }
    }

    /// Whether every frame of `[start, start + frames)` can be read now: in
    /// memory, or never to be (past the end, or a file that will not
    /// decode). Never waits.
    #[must_use]
    pub fn ready(&self, start: usize, frames: usize) -> bool {
        match &self.kind {
            Kind::Whole(_) => true,
            Kind::Paged(file, _) => {
                if file.block_frames == 0 || frames == 0 {
                    return true;
                }
                let last = start.saturating_add(frames - 1) / file.block_frames;
                (start / file.block_frames..=last).all(|block| file.settled(block))
            }
        }
    }

    /// One frame, or `None` where there is none in memory. Not for the
    /// callback: it waits for a block that is being put in.
    #[must_use]
    pub fn frame(&self, index: usize) -> Option<(f32, f32)> {
        match &self.kind {
            Kind::Whole(buffer) => Some((
                *buffer.samples.get(index * 2)?,
                *buffer.samples.get(index * 2 + 1)?,
            )),
            Kind::Paged(file, _) => {
                if file.block_frames == 0 {
                    return None;
                }
                let held = file.slot(index / file.block_frames)?.held.read();
                let samples = &held.as_ref()?.samples;
                let at = (index % file.block_frames) * 2;
                Some((*samples.get(at)?, *samples.get(at + 1)?))
            }
        }
    }

    /// **The waiting read.** `[start, start + frames)` as interleaved samples,
    /// shorter where the source ends first. Blocks that are not in memory are
    /// decoded on this thread.
    ///
    /// `exact` is an export's ask: every sample the one a decode of the whole
    /// file holds there, whatever that costs. Without it a block a landing
    /// decoded will do (see [`SoundReader::read`]).
    #[must_use]
    pub fn read(self: &Arc<Self>, start: usize, frames: usize, exact: bool) -> Vec<f32> {
        match &self.kind {
            Kind::Whole(buffer) => {
                let len = buffer.samples.len() & !1;
                let from = start.saturating_mul(2).min(len);
                let to = start.saturating_add(frames).saturating_mul(2).min(len);
                buffer.samples[from..to].to_vec()
            }
            Kind::Paged(file, _) => {
                let mut out = Vec::with_capacity(frames.min(1 << 24) * 2);
                let stamp = now();
                let end = start.saturating_add(frames);
                let mut at = start;
                while at < end && file.block_frames > 0 {
                    let block = at / file.block_frames;
                    let within = at % file.block_frames;
                    let n = (file.block_frames - within).min(end - at);
                    let verified = if exact && n < file.block_frames {
                        self.verified(file, block, within..within + n, stamp)
                    } else {
                        None
                    };
                    let Some(held) = verified.or_else(|| self.block(block, exact, stamp)) else {
                        break;
                    };
                    let len = held.samples.len() & !1;
                    let from = (within * 2).min(len);
                    let to = ((within + n) * 2).min(len);
                    out.extend_from_slice(&held.samples[from..to]);
                    if to - from < n * 2 {
                        break;
                    }
                    at += n;
                }
                out
            }
        }
    }

    /// The blocks `[start, start + frames)` touches, for a file. `None` for a
    /// whole buffer, which has none to fetch.
    fn blocks(&self, start: usize, frames: usize) -> Option<std::ops::Range<usize>> {
        let Kind::Paged(file, _) = &self.kind else {
            return None;
        };
        if frames == 0 || file.block_frames == 0 {
            return None;
        }
        Some(start / file.block_frames..start.saturating_add(frames - 1) / file.block_frames + 1)
    }

    /// Mark the blocks under `[start, start + frames)` as wanted at `stamp`
    /// and answer the first of them that is not in memory, if any, with how
    /// many frames into the stretch it begins.
    pub(crate) fn want(&self, start: usize, frames: usize, stamp: u64) -> Option<(usize, usize)> {
        let Kind::Paged(file, _) = &self.kind else {
            return None;
        };
        let mut first = None;
        for block in self.blocks(start, frames)? {
            if let Some(slot) = file.slot_made(block) {
                slot.used.store(stamp, Ordering::Relaxed);
            }
            if first.is_none() && !file.settled(block) {
                first = Some((block, (block * file.block_frames).saturating_sub(start)));
            }
        }
        first
    }

    /// Block `index` of a file, decoded now if it is not in memory. Waits.
    /// `None` for a buffer, a file that will not decode, or a block past the
    /// last table.
    pub(crate) fn block(
        self: &Arc<Self>,
        index: usize,
        exact: bool,
        stamp: u64,
    ) -> Option<Arc<Block>> {
        self.read_block(index, exact, stamp, &AtomicBool::new(false))
    }

    pub(crate) fn prepare(
        self: &Arc<Self>,
        start: usize,
        frames: usize,
        exact: bool,
        stamp: u64,
        cancel: &AtomicBool,
    ) {
        let Some(blocks) = self.blocks(start, frames) else {
            return;
        };
        for block in blocks {
            if cancel.load(Ordering::Relaxed)
                || self.read_block(block, exact, stamp, cancel).is_none()
            {
                break;
            }
        }
    }

    fn read_block(
        self: &Arc<Self>,
        index: usize,
        exact: bool,
        stamp: u64,
        cancel: &AtomicBool,
    ) -> Option<Arc<Block>> {
        let Kind::Paged(file, _) = &self.kind else {
            return None;
        };
        let slot = file.slot_made(index)?;
        slot.used.store(stamp, Ordering::Relaxed);
        if let Some(held) = slot.held.read().as_ref() {
            if held.exact || !exact {
                return Some(Arc::clone(held));
            }
        }
        if file.failed.load(Ordering::Relaxed) {
            return None;
        }
        let Some(pool) = file.pool.upgrade() else {
            // The pool has gone, so nothing will ever decode this: silence,
            // and nobody left waiting for it.
            file.failed.store(true, Ordering::Relaxed);
            return None;
        };
        let start = index.checked_mul(file.block_frames)?;
        let sound = match &self.kind {
            Kind::Paged(_, Feed::Media(sound)) => sound,
            Kind::Paged(_, Feed::Mix(mix)) => {
                let count = file.total()?.saturating_sub(start).min(file.block_frames);
                if count == 0 {
                    return None;
                }
                let block = Arc::new(mix.read(start, count, exact, cancel)?);
                pool.keep(file, index, Arc::clone(&block), stamp);
                return Some(block);
            }
            Kind::Whole(_) => return None,
        };
        let start = start as u64;
        let (generation, mut reader) = pool.reader(file, sound, self.rate, start, exact)?;
        let block = match reader.read_until(start, file.block_frames, exact, cancel) {
            Err(lumit_media::MediaError::Interrupted) => return None,
            Ok((samples, exact)) => Arc::new(Block { samples, exact }),
            Err(_) => {
                // A file that fails part way is not asked again: the rest of
                // it is silence, as a file that would not open is.
                file.failed.store(true, Ordering::Relaxed);
                return None;
            }
        };
        if let Some(total) = reader.total() {
            file.total.store(total, Ordering::Relaxed);
        }
        pool.put_back(generation, file.id, reader);
        pool.keep(file, index, Arc::clone(&block), stamp);
        Some(block)
    }
}

/// A stamp for "wanted now": milliseconds on a clock that starts with the
/// process. A block is stamped with the moment it is wanted until, and the
/// pool drops the block whose moment is furthest past.
///
/// A clock and not a counter, so that the thread filling ahead of the
/// playhead can want its blocks a little into the future
/// ([`crate::plan::MixPlan::fill_step`]) and an export reading through the same
/// pool at full speed does not push them out between two of its passes. It
/// decides only which block is dropped, never what a block holds, so nothing
/// that is rendered depends on it.
#[must_use]
pub fn now() -> u64 {
    static START: OnceLock<web_time::Instant> = OnceLock::new();
    let start = START.get_or_init(web_time::Instant::now);
    u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX - 1) + 1
}

/// The process's own pool: every file the mixer, the export and the previews
/// read shares its budget.
#[must_use]
pub fn pool() -> &'static Arc<Pool> {
    static POOL: OnceLock<Arc<Pool>> = OnceLock::new();
    POOL.get_or_init(|| Pool::new(DEFAULT_BUDGET_BYTES))
}

struct OpenReader {
    source: u64,
    reader: SoundReader,
    used: u64,
}

#[derive(Default)]
struct PoolState {
    /// Every sound anybody has asked for, by file, streams and rate.
    /// Compacted when it passes [`KEPT_SOURCES`]: a source nothing else holds
    /// and that holds no block is forgotten, and made again for nothing if it
    /// is asked for.
    sources: HashMap<(SoundSource, u32), Arc<Source>>,
    held: Vec<(Arc<Pages>, usize)>,
    readers: Vec<OpenReader>,
    generation: u64,
    next_id: u64,
}

pub struct Pool {
    budget: usize,
    bytes: AtomicUsize,
    state: Mutex<PoolState>,
}

impl Pool {
    #[must_use]
    pub fn new(budget_bytes: usize) -> Arc<Pool> {
        Arc::new(Pool {
            budget: budget_bytes,
            bytes: AtomicUsize::new(0),
            state: Mutex::new(PoolState::default()),
        })
    }

    /// `sound` at `rate`, the same [`Source`] for every asker so two clips of
    /// one file share its blocks. Two that play different streams of it do
    /// not: each is a sound of its own. Opens nothing: a file that is missing
    /// or silent is found out when a block of it is first wanted.
    #[must_use]
    pub fn source(self: &Arc<Self>, sound: &SoundSource, rate: u32) -> Arc<Source> {
        let mut state = self.state.lock();
        if let Some(source) = state.sources.get(&(sound.clone(), rate)) {
            if sound.is_there() {
                source.try_again();
            }
            return Arc::clone(source);
        }
        if state.sources.len() >= KEPT_SOURCES {
            state.sources.retain(|_, s| {
                Arc::strong_count(s) > 1
                    || matches!(&s.kind, Kind::Paged(pages,_) if Arc::strong_count(pages) > 1)
            });
        }
        state.next_id += 1;
        let source = Arc::new(Source {
            rate,
            kind: Kind::Paged(
                self.pages(state.next_id, BLOCK_SECONDS * rate as usize, None),
                Feed::Media(sound.clone()),
            ),
        });
        state
            .sources
            .insert((sound.clone(), rate), Arc::clone(&source));
        source
    }

    #[must_use]
    pub fn mix(
        self: &Arc<Self>,
        rate: u32,
        frames: usize,
        mix: Box<dyn SampleStream>,
    ) -> Arc<Source> {
        let chunk = (rate as usize / 4)
            .max(frames.div_ceil(TABLES * TABLE_BLOCKS))
            .max(1);
        Arc::new(Source {
            rate,
            kind: Kind::Paged(self.pages(0, chunk, Some(frames)), Feed::Mix(mix)),
        })
    }

    fn pages(self: &Arc<Self>, id: u64, block_frames: usize, total: Option<usize>) -> Arc<Pages> {
        Arc::new(Pages {
            index: OnceLock::new(),
            pool: Arc::downgrade(self),
            id,
            block_frames,
            tables: std::array::from_fn(|_| OnceLock::new()),
            failed: AtomicBool::new(false),
            total: AtomicU64::new(total.map_or(u64::MAX, |n| n as u64)),
        })
    }

    #[must_use]
    pub fn file(self: &Arc<Self>, path: &Path, rate: u32) -> Arc<Source> {
        self.source(&SoundSource::file(path), rate)
    }

    #[must_use]
    pub fn resident_bytes(&self) -> usize {
        self.bytes.load(Ordering::Relaxed)
    }

    /// An open reader for `file`: one standing at `start` if there is one,
    /// else one that reaches it by decoding on, else any when a landing will
    /// do, else a fresh one. `None` when the file will not open, which marks
    /// it failed.
    fn reader(
        &self,
        file: &Pages,
        sound: &SoundSource,
        rate: u32,
        start: u64,
        exact: bool,
    ) -> Option<(u64, SoundReader)> {
        let (generation, taken) = {
            let mut state = self.state.lock();
            let of_file = |r: &OpenReader| r.source == file.id;
            let at = state
                .readers
                .iter()
                .position(|r| of_file(r) && r.reader.reaches(start, exact) == Some(0))
                .or_else(|| {
                    state
                        .readers
                        .iter()
                        .enumerate()
                        .filter(|(_, r)| of_file(r))
                        .filter_map(|(i, r)| Some((r.reader.reaches(start, exact)?, i)))
                        .min()
                        .map(|(_, i)| i)
                })
                .or_else(|| {
                    // A landing does not care where the reader stood. An exact
                    // read does: one that cannot walk there starts again from
                    // the top, and would take the playing clip's reader with
                    // it.
                    (!exact)
                        .then(|| state.readers.iter().position(of_file))
                        .flatten()
                });
            (
                state.generation,
                at.map(|i| state.readers.swap_remove(i).reader),
            )
        };
        if let Some(reader) = taken {
            return Some((generation, reader));
        }
        // Opened with nothing held: it is a file access and an FFmpeg call.
        match SoundReader::open(sound, rate) {
            Ok(mut reader) => {
                if let Some(total) = file.total() {
                    reader.set_total(total as u64);
                }
                Some((generation, reader))
            }
            Err(_) => {
                file.failed.store(true, Ordering::Relaxed);
                None
            }
        }
    }

    pub fn release_readers(&self) {
        let readers = {
            let mut state = self.state.lock();
            state.generation = state.generation.wrapping_add(1);
            std::mem::take(&mut state.readers)
        };
        drop(readers);
    }

    fn put_back(&self, generation: u64, source: u64, reader: SoundReader) {
        let mut state = self.state.lock();
        if state.generation != generation {
            return;
        }
        state.readers.push(OpenReader {
            source,
            reader,
            used: now(),
        });
        if state.readers.len() > OPEN_READERS {
            if let Some(stalest) = state
                .readers
                .iter()
                .enumerate()
                .min_by_key(|(_, r)| r.used)
                .map(|(i, _)| i)
            {
                let removed = state.readers.swap_remove(stalest);
                drop(state);
                drop(removed);
            }
        }
    }

    /// Put a decoded block in its slot and, if that takes the pool over its
    /// budget, drop the blocks that have gone longest unwanted. A block wanted
    /// until `stamp` or later is never dropped to make room: the caller is
    /// about to read those, and so is whoever stamped the later ones.
    fn keep(&self, file: &Arc<Pages>, index: usize, block: Arc<Block>, stamp: u64) {
        let Some(slot) = file.slot_made(index) else {
            return;
        };
        let bytes = block.samples.len() * std::mem::size_of::<f32>();
        let mut state = self.state.lock();
        let mut held = slot.held.write();
        if held.as_ref().is_some_and(|old| old.exact && !block.exact) {
            return;
        }
        let was = held.replace(block);
        drop(held);
        slot.there.store(true, Ordering::Relaxed);
        match was {
            Some(old) => {
                self.bytes.fetch_sub(
                    old.samples.len() * std::mem::size_of::<f32>(),
                    Ordering::Relaxed,
                );
            }
            None => state.held.push((Arc::clone(file), index)),
        }
        self.bytes.fetch_add(bytes, Ordering::Relaxed);
        if self.bytes.load(Ordering::Relaxed) <= self.budget {
            return;
        }
        // Over: drop the stalest down to seven eighths, so the next block in
        // does not have to do this again.
        let used = |(s, b): &(Arc<Pages>, usize)| {
            s.slot(*b)
                .map_or(0, |slot| slot.used.load(Ordering::Relaxed))
        };
        state.held.sort_by_key(used);
        let floor = self.budget / 8 * 7;
        let mut kept = Vec::with_capacity(state.held.len());
        for entry in std::mem::take(&mut state.held) {
            if self.bytes.load(Ordering::Relaxed) > floor && used(&entry) < stamp {
                self.drop_block(&entry.0, entry.1);
            } else {
                kept.push(entry);
            }
        }
        state.held = kept;
    }

    /// Take one block out of memory. The write lock waits for a callback that
    /// is reading it, so the samples are freed here and never there.
    fn drop_block(&self, file: &Pages, index: usize) {
        let Some(slot) = file.slot(index) else {
            return;
        };
        slot.there.store(false, Ordering::Relaxed);
        if let Some(old) = slot.held.write().take() {
            self.bytes.fetch_sub(
                old.samples.len() * std::mem::size_of::<f32>(),
                Ordering::Relaxed,
            );
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
pub(crate) mod tests {
    use super::*;
    use std::path::PathBuf;

    pub(crate) struct Scratch(pub PathBuf);

    impl Scratch {
        pub(crate) fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("lumit-audio-{}-{name}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A WAV of `seconds` of a ramp that never repeats, so a block out of
    /// place cannot pass for the right one: frame `n` holds `n` on the left
    /// and its negative on the right, scaled into range.
    pub(crate) fn ramp_wav(dir: &Path, name: &str, rate: u32, seconds: usize) -> PathBuf {
        let frames = rate as usize * seconds;
        let mut bytes = Vec::with_capacity(44 + frames * 4);
        let data = (frames * 4) as u32;
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&rate.to_le_bytes());
        bytes.extend_from_slice(&(rate * 4).to_le_bytes());
        bytes.extend_from_slice(&4u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data.to_le_bytes());
        for n in 0..frames {
            let v = ((n * 7919) % 30_000) as i16 - 15_000;
            bytes.extend_from_slice(&v.to_le_bytes());
            bytes.extend_from_slice(&(-v).to_le_bytes());
        }
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn the_pool_drops_the_stalest_block_and_reads_the_same_sound_back() {
        const RATE: u32 = 8_000;
        let dir = Scratch::new("pool");
        let path = ramp_wav(&dir.0, "ramp.wav", RATE, 21);
        let whole = lumit_media::audio::decode_all(&path, RATE).unwrap();
        let block_bytes = BLOCK_SECONDS * RATE as usize * 2 * 4;

        let pool = Pool::new(block_bytes * 3);
        let source = pool.file(&path, RATE);
        assert!(Arc::ptr_eq(&source, &pool.file(&path, RATE)));
        assert_eq!(source.frames(), None, "nothing is opened to make a source");

        let mut heard = 0;
        let missed = source.read_runs(0, 100, |_, run| heard += run.len());
        assert_eq!((missed, heard), (100, 0));
        assert_eq!(pool.resident_bytes(), 0);

        for block in 0..6 {
            assert!(source.block(block, false, block as u64 + 1).is_some());
            assert!(pool.resident_bytes() <= block_bytes * 3, "block {block}");
        }
        let there = |b: usize| source.read_runs(b * 2 * RATE as usize, 1, |_, _| {}) == 0;
        assert!(!there(0) && !there(1), "the stalest were dropped");
        assert!(there(5), "the newest is in memory");

        let from = 2 * RATE as usize - 5;
        let got = source.read(from, 9 * 2 * RATE as usize, true);
        assert!(got == whole.samples[from * 2..(from + 9 * 2 * RATE as usize) * 2]);
        let tail = source.read(20 * RATE as usize, 5 * RATE as usize, true);
        assert!(tail == whole.samples[20 * RATE as usize * 2..]);
        assert_eq!(source.frames(), Some(whole.frames()));
        assert_eq!(source.frames_exactly(), whole.frames());

        let at = 20 * RATE as usize;
        let mut run_of = Vec::new();
        let missed = source.read_runs(at, 4 * RATE as usize, |off, run| {
            assert_eq!(off, 0);
            run_of.extend_from_slice(run);
        });
        assert_eq!(missed, 0, "past the end is silence, not sound that is late");
        assert!(run_of == whole.samples[at * 2..]);

        if let Kind::Paged(file, _) = &source.kind {
            let stale = Arc::new(Block {
                samples: vec![0.; tail.len()],
                exact: false,
            });
            pool.keep(file, at / file.block_frames, stale, now());
            assert_eq!(source.read(at, RATE as usize, false), tail);
        }

        let sound = std::fs::read(&path).unwrap();
        let back = dir.0.join("back.wav");
        let saved = std::time::SystemTime::now();
        let put = |bytes: &[u8]| {
            std::fs::write(&back, bytes).unwrap();
            let file = std::fs::File::options().write(true).open(&back).unwrap();
            file.set_modified(saved).unwrap();
        };
        put(&vec![0; sound.len()]);
        let source = pool.file(&back, RATE);
        assert_eq!(source.frames_exactly(), 0);
        assert!(source.read(0, 100, true).is_empty());
        put(&sound);
        assert!(source.read(0, 100, true).is_empty());
        assert!(Arc::ptr_eq(&source, &pool.file(&back, RATE)));
        assert!(source.read(0, 100, true) == whole.samples[..200]);

        let gone = pool.file(Path::new("/definitely/not/a/file.wav"), RATE);
        assert!(gone.block(0, false, now()).is_none());
        assert_eq!(gone.read_runs(0, 100, |_, _| {}), 0);
        assert!(gone.read(0, 100, true).is_empty());
    }

    #[test]
    fn exact_reads_only_trust_the_part_of_a_seek_that_matched_the_original(
    ) -> Result<(), Box<dyn std::error::Error>> {
        const RATE: u32 = 8_000;
        let dir = Scratch::new("index");
        let path = ramp_wav(&dir.0, "source.wav", RATE, 4);
        let index = dir.0.join("samples");
        let whole = lumit_media::audio::decode_all(&path, RATE)?;
        let mut builder = checks::Builder::new(RATE);
        let boundary = 16_131;
        for (start, end) in [(0, boundary), (boundary, whole.frames())] {
            builder
                .observe(
                    start as u64,
                    &whole.samples[start * 2..end * 2],
                    end == whole.frames(),
                )
                .ok_or("missing sample index")?
                .save(&index)?;
        }
        let pool = Pool::new(DEFAULT_BUDGET_BYTES);
        let source = pool.file(&path, RATE);
        source.use_sample_index(|| Some(index));
        let Kind::Paged(file, _) = &source.kind else {
            return Err("missing source".into());
        };
        let start = file.block_frames;
        let mut landed = whole.samples[start * 2..].to_vec();
        landed[1200] += 0.00001;
        pool.keep(
            file,
            1,
            Arc::new(Block {
                samples: landed,
                exact: false,
            }),
            now(),
        );
        assert_eq!(
            source.read(start + 113, 241, true),
            whole.samples[(start + 113) * 2..(start + 354) * 2]
        );
        assert!(!source.block(1, false, now()).ok_or("missing block")?.exact);
        assert!(
            source.read(start + 318, 321, true)
                == whole.samples[(start + 318) * 2..(start + 639) * 2]
        );
        assert!(source.block(1, false, now()).ok_or("missing block")?.exact);
        Ok(())
    }
}
