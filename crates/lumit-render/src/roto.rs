//! The roto propagation job, the `roto/` sidecar, and the store the render path
//! reads (docs/impl/roto.md §5–§8).
//!
//! # In plain terms
//!
//! The user scribbles on one frame and the engine cuts the subject out of it.
//! **Propagate** is what turns that one cut-out into a cut-out on every frame of
//! the shot, and this file is the whole of that: the work, where it happens,
//! where its answers are kept, and what happens when the user changes their mind
//! half way through.
//!
//! **It happens somewhere else.** One propagation at a time, on a thread spawned
//! for it and named `lumit-roto` — never a pool worker, for the reason decoding
//! never is (docs/05 §2): it holds a decoder open, it stalls on seeks, and it
//! runs for a minute. You keep editing while it runs. A second request while one
//! is in flight is answered `Busy` rather than queued: two of them share one
//! disk and one graphics card and halve each other.
//!
//! **It can be stopped, and stopping keeps what it had.** This is the one place
//! this job differs from the camera tracker's, and it is deliberate. A
//! cancelled *track* throws its half-solve away, because half a camera path
//! adjusted toward an answer it never reached is not an answer. A cancelled
//! *propagation* has fifty finished mattes, each correct, each correctly
//! named — so they are written, the span says how far it got, and a later
//! Propagate carries on from them instead of starting again.
//!
//! **It is not done twice.** A matte depends on the file's bytes, the settings,
//! the base frame and the strokes between the base and that frame
//! ([`lumit_core::roto`]), and on nothing else. Each frame is filed beside the
//! fingerprint of exactly those strokes — its **chain hash** — so a
//! re-propagation after a correction *copies* every frame whose fingerprint
//! still matches and re-solves only the ones that changed. Correcting frame 200
//! of 300 re-solves a hundred frames, not three hundred, and the tests assert
//! that by counting solves rather than by timing them.
//!
//! **It refuses rather than pretends.** No fingerprint, no cache to key
//! (`Offline`); no GPU flow on this device, and the CPU oracle at seconds a pair
//! would misrepresent a minutes-long job as hung (`FlowUnavailable`); one at a
//! time (`Busy`); Propagate before any stroke (`NoBaseFrame`). Every one is a
//! refusal and none is a fault.
//!
//! # What the store hands back
//!
//! A [`RotoRun`] per Roto brush **instance** — not per media, unlike a camera
//! solve: two brushes on one clip are two subjects cut two ways, and the strokes
//! that made them are the effect's own. The render path asks it for one frame's
//! matte, gets a full-raster gray8 plane back through a small
//! decompressed-frame cache, and holds no lock while it uses it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use lumit_core::model::{Document, EffectInstance, Fingerprint};
use lumit_core::planes::sources;
use lumit_core::roto::{brushes, chain_hash, RotoBlock, RotoSettings, RotoStrokeKind};
use lumit_core::sequence::ClipSource;
use lumit_roto::{
    solve::RotoSolver, stroke::base_seeds, stroke::RotoStroke, stroke::Seeds, stroke::StrokeKind,
    warp::FlowField, FrameRgb,
};
use uuid::Uuid;

use crate::sidecar;

use crate::frames::RotoFrames;

/// What names one propagation's file: the media's own content, and everything
/// [`lumit_core::roto::key_hash`] covers (the tier version, the settings, the
/// base frame, the whole stroke table and the whole prompt table).
///
/// Two halves rather than one hash, because the note asks for a name whose
/// **media prefix** can be enumerated: a re-propagation after a correction has a
/// different key and must still be able to find the previous run's file to copy
/// frames out of. Sixteen bytes each — 2^128 either side is not a collision
/// anybody will meet, and a 129-character file name is a nuisance on every
/// platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RotoKey {
    media: [u8; 16],
    run: [u8; 16],
    /// The frames are a comp's, rendered, and not a file's. Nothing in the
    /// name says what that comp looked like when it was read, so a press of
    /// Propagate reads it again rather than believing the files from last
    /// time.
    rendered: Option<([u8; 16], Uuid)>,
}

impl RotoKey {
    #[must_use]
    pub fn new(fingerprint: &Fingerprint, block: &RotoBlock, settings: RotoSettings) -> Self {
        let mut h = blake3::Hasher::new();
        h.update(b"lumit-roto/media/");
        h.update(&fingerprint.size.to_le_bytes());
        h.update(fingerprint.head_tail_hash.as_bytes());
        Self::named(&h, block, settings)
    }

    /// The key for the nested comp `comp`, propagated for `instance` on a
    /// Precomp layer. Named by who asked and what they asked about, since a
    /// comp has no content to hash the way a file has.
    #[must_use]
    pub fn rendered(
        doc: Uuid,
        instance: Uuid,
        comp: Uuid,
        block: &RotoBlock,
        settings: RotoSettings,
    ) -> Self {
        let mut h = blake3::Hasher::new();
        h.update(b"lumit-roto/comp/");
        h.update(instance.as_bytes());
        h.update(comp.as_bytes());
        let older = Self::named(&h, block, settings).media;
        h.update(doc.as_bytes());
        RotoKey {
            rendered: Some((older, comp)),
            ..Self::named(&h, block, settings)
        }
    }

    fn older(self) -> Option<Self> {
        self.rendered.map(|(media, _)| RotoKey { media, ..self })
    }

    fn named(media_hash: &blake3::Hasher, block: &RotoBlock, settings: RotoSettings) -> Self {
        let mut media = [0u8; 16];
        media.copy_from_slice(&media_hash.finalize().as_bytes()[..16]);
        RotoKey {
            media,
            run: Self::run_of(block, settings),
            rendered: None,
        }
    }

    fn run_of(block: &RotoBlock, settings: RotoSettings) -> [u8; 16] {
        let mut run = [0u8; 16];
        run.copy_from_slice(&lumit_core::roto::key_hash(block, settings)[..16]);
        run
    }

    fn prefix(&self) -> String {
        self.media.iter().map(|b| format!("{b:02x}")).collect()
    }

    pub(crate) fn file_name(&self) -> String {
        let run: String = self.run.iter().map(|b| format!("{b:02x}")).collect();
        format!("{}-{run}.lrot", self.prefix())
    }
}

pub struct RotoJob {
    pub instance: Uuid,
    /// What the sidecar calls it, or `None` for a source with no fingerprint —
    /// which is [`RotoFailure::Offline`], refused before a thread is spawned.
    pub key: Option<RotoKey>,
    pub settings: RotoSettings,
    /// The strokes, the prompts and the base frame, copied off the document at
    /// the moment the button was pressed. A run is of one table, not of a live
    /// document that may move under it.
    pub block: RotoBlock,
    /// Opens the frames, **on the worker thread**.
    pub open: Box<dyn FnOnce() -> Option<Box<dyn RotoFrames>> + Send>,
    /// Opens the segmentation model, on that same thread and only where the
    /// base frame actually asks for one, so a brush seeded by its strokes
    /// never waits on a graph compile, and a prompted brush drops the model as
    /// soon as the base frame is cut.
    pub model: Box<dyn FnOnce() -> Result<Box<dyn RotoModel>, RotoFailure> + Send>,
    /// `false` asks only for a cache hit: the warm pass a project open makes,
    /// which must never start propagating a shot nobody asked about.
    pub propagate: bool,
    /// Solve no further than this **source** frame — the release-time "show me
    /// this frame now" a committed scribble asks for. The walk runs
    /// toward it from the base and stops the moment it is filed; the other
    /// direction only *copies* frames an earlier run can lend, so one frame's
    /// feedback never turns into a propagation nobody pressed for. `None` — a
    /// press of Propagate — walks to both ends as ever.
    pub stop_after: Option<i64>,
    /// The source frames the walk may reach, first and last, or `None` for
    /// the whole shot: the brush's Frames row, mapped onto the source by
    /// whoever pressed. Widened to take in the base frame.
    pub range: Option<(i64, i64)>,
}

impl RotoJob {
    /// Whether this run reads every frame again and lends itself nothing: a
    /// press of Propagate over a nested comp, which may have been edited since
    /// the files from last time were written. A stop-after ask still borrows
    /// from them, so a scribble's own frame comes back as quickly as it does
    /// on footage.
    fn rereads(&self) -> bool {
        self.propagate
            && self.stop_after.is_none()
            && self.key.is_some_and(|k| k.rendered.is_some())
    }
}

/// How far a propagation has got. Read, never subscribed to — the interface
/// samples it as it repaints, exactly as it samples the cache bar.
#[derive(Debug, Clone, PartialEq)]
pub enum Progress {
    Queued,
    /// Solving: `done` of `total` frames, `reused` of them copied from a
    /// previous run rather than solved. The second number is what makes prefix
    /// reuse visible to the person waiting.
    Solving {
        done: usize,
        total: usize,
        reused: usize,
    },
    Done,
    /// Stopped between frames. **The finished prefix was kept** — see the
    /// module note.
    Cancelled,
    Failed(RotoFailure),
}

/// Why a propagation did not produce mattes. Every variant is a refusal rather
/// than a fault, and every one is a **closed** enum with no free text in it, so
/// the bridge can hand the interface a reason rather than an English sentence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RotoFailure {
    #[error("the media is offline")]
    Offline,
    /// No GPU flow on this device. The CPU oracle at seconds a pair would
    /// misrepresent a minutes-long job as hung, and mixing backends would break
    /// the byte-identical rebuild claim, so the honest answer is the refusal.
    #[error("optical flow is not available on this device")]
    FlowUnavailable,
    #[error("another propagation is running")]
    Busy,
    #[error("there is no base frame to propagate from")]
    NoBaseFrame,
    #[error("the media could not be read")]
    Unreadable,
    #[error("the media has no frames to propagate through")]
    NoFrames,
    /// The base frame's own solve had nothing to work from — every stroke fell
    /// outside the picture, or claimed one side only with no border to answer
    /// it.
    #[error("the base frame's strokes do not describe a subject")]
    NoSeeds,
    /// The seed row asks for a segmentation model and this machine has not got
    /// one: no runtime, or no pack (docs/impl/addons.md §6.2).
    #[error("the segmentation model this brush asks for is not installed")]
    ModelMissing,
    /// The model is installed and would not open or would not run. Its own
    /// words are dropped here: a reason crosses the bridge, never a sentence.
    #[error("the segmentation model would not run here")]
    ModelFailed,
}

impl RotoFailure {
    /// The Roto brush's reading of what the model crate answered.
    ///
    /// The detail a library wrote is dropped on purpose: this enum is what the
    /// bridge hands the interface, and a sentence from ONNX Runtime is not
    /// something a reason can carry (§9).
    fn of(e: &lumit_ml::error::MlError) -> Self {
        use lumit_ml::error::MlError as E;
        match e {
            E::RuntimeMissing
            | E::RuntimeFailed(_)
            | E::RuntimeInUse
            | E::PackMissing(_)
            | E::NotInstalled => RotoFailure::ModelMissing,
            E::PackUnreadable
            | E::Invalid(_)
            | E::Busy
            | E::ModelFailed(_)
            | E::ShapeMismatch
            | E::Cancelled => RotoFailure::ModelFailed,
        }
    }
}

/// A segmentation model, as the base frame's seeding uses one.
///
/// A trait and not the concrete type, so the whole seeding path (the prompt,
/// the seeds, the strokes stamped over them, the solve, the record) is tested
/// on every machine with a model the test wrote down, and none of it waits on a
/// runtime nobody installed on a CI runner. The real one is [`open_segment`].
///
/// The frame is read once and kept inside the model for the length of the run,
/// because the encoder is nearly the whole cost and a second ask about the same
/// frame should pay the decoder alone (docs/impl/addons.md §6.2).
pub trait RotoModel {
    fn embed(&mut self, rgba: &[u8], width: u32, height: u32) -> Result<(), RotoFailure>;
    /// What the taps point at, as a coverage per pixel of the frame just read.
    fn mask(&mut self, points: &[(f32, f32)], labels: &[u8]) -> Result<Vec<f32>, RotoFailure>;
    /// What made this matte, for the record's provenance (§7): the provider
    /// first, then the pack and the runtime.
    fn made_with(&self) -> String;
}

struct SegmentModel {
    model: lumit_ml::segment::Segment,
    frame: Option<lumit_ml::segment::Embedding>,
}

impl RotoModel for SegmentModel {
    fn embed(&mut self, rgba: &[u8], width: u32, height: u32) -> Result<(), RotoFailure> {
        self.frame = Some(
            self.model
                .embed(rgba, width, height)
                .map_err(|e| RotoFailure::of(&e))?,
        );
        Ok(())
    }

    fn mask(&mut self, points: &[(f32, f32)], labels: &[u8]) -> Result<Vec<f32>, RotoFailure> {
        let frame = self.frame.as_ref().ok_or(RotoFailure::ModelFailed)?;
        self.model
            .mask(frame, points, labels)
            .map_err(|e| RotoFailure::of(&e))
    }

    fn made_with(&self) -> String {
        // The pack and its hash as well as the provider, because §7's point is
        // that a matte can be asked later which pack seeded it, and an updated
        // pack under the same id answers that only by its hash.
        let runtime = match lumit_ml::runtime::status() {
            lumit_ml::runtime::RuntimeStatus::Loaded { version, .. } => version,
            _ => String::new(),
        };
        let hash: String = self
            .model
            .identity()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        format!(
            "{}; {}; {hash}; ONNX Runtime {runtime}",
            self.model.provider(),
            self.model.pack()
        )
    }
}

fn open_segment() -> Result<Box<dyn RotoModel>, RotoFailure> {
    lumit_ml::segment::Segment::open()
        .map(|model| Box::new(SegmentModel { model, frame: None }) as Box<dyn RotoModel>)
        .map_err(|e| RotoFailure::of(&e))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Requested {
    Started,
    Refused(RotoFailure),
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct FrameRecord {
    frame: i64,
    /// [`lumit_core::roto::chain_hash`] for this frame — what decides, on its
    /// own, whether a later run may copy this matte instead of solving it.
    chain: [u8; 32],
    /// `(x, y, width, height)` of the matte's non-empty box. A matte that is
    /// empty everywhere has a zero-sized box and no pixels at all.
    bbox: [u32; 4],
    /// gray8 inside the box, LZ4. Long runs of 0 and 255 are what a matte is
    /// mostly made of, so this is tens of kilobytes where the raw plane is two
    /// megabytes.
    lz4: Vec<u8>,
}

#[derive(Debug)]
pub struct RotoRun {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    /// How many frames the **clip** has, against which the propagated span is a
    /// whole answer or a partial one.
    pub clip_frames: usize,
    /// The span actually propagated, inclusive. Outside it the effect is a
    /// passthrough — never a held neighbouring matte.
    pub first_frame: i64,
    pub last_frame: i64,
    /// What seeded the base frame, when a model did: the provider, the pack
    /// and its hash, and the runtime version (docs/impl/addons.md §7). Empty
    /// for a run seeded by its strokes, which is every run before this
    /// existed.
    pub made_with: String,
    /// Ascending by frame, so a lookup is a binary search.
    records: Vec<FrameRecord>,
    warm: Mutex<Vec<(i64, Arc<Vec<u8>>)>>,
}

/// How many decompressed planes stay warm. Four covers a scrub back and forth
/// over a boundary; each is two megabytes at 1080p.
const WARM_FRAMES: usize = 4;

impl RotoRun {
    fn index(&self, frame: i64) -> Option<usize> {
        self.records.binary_search_by_key(&frame, |r| r.frame).ok()
    }

    /// Whether the clip runs on past what was propagated — cancelled part-way,
    /// or the frames stopped decoding.
    #[must_use]
    pub fn is_partial(&self) -> bool {
        let clip = i64::try_from(self.clip_frames).unwrap_or(i64::MAX);
        self.first_frame > 0 || self.last_frame + 1 < clip
    }

    #[must_use]
    pub fn chain(&self, frame: i64) -> Option<[u8; 32]> {
        Some(self.records.get(self.index(frame)?)?.chain)
    }

    /// Frame `frame`'s matte as a full-raster gray8 plane, or `None` outside the
    /// propagated span.
    ///
    /// The `Arc` is cloned out from under the lock, so nothing is held while the
    /// caller uploads it (docs/14 §1.3).
    #[must_use]
    pub fn matte(&self, frame: i64) -> Option<Arc<Vec<u8>>> {
        if let Ok(warm) = self.warm.lock() {
            if let Some((_, plane)) = warm.iter().find(|(f, _)| *f == frame) {
                return Some(Arc::clone(plane));
            }
        }
        let record = self.records.get(self.index(frame)?)?;
        let plane = Arc::new(expand(record, self.width, self.height));
        if let Ok(mut warm) = self.warm.lock() {
            warm.insert(0, (frame, Arc::clone(&plane)));
            warm.truncate(WARM_FRAMES);
        }
        Some(plane)
    }
}

mod records;
use records::*;
pub(crate) use records::{lz4_advertised_size, raster_is_sane};

/// The inverse: crop a full-raster gray8 plane to its non-empty box and
/// compress it.
///
/// Shared with the planes tier's matte arm ([`crate::planes`]), which keeps its
/// coverage exactly the way this one does and for the same reason: a matte is
/// mostly a subject in a box with nothing around it.
pub(crate) fn shrink(plane: &[u8], width: u32, height: u32) -> ([u32; 4], Vec<u8>) {
    let (w, h) = (width as usize, height as usize);
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0usize, 0usize);
    for y in 0..h {
        for x in 0..w {
            if plane.get(y * w + x).copied().unwrap_or(0) != 0 {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
        }
    }
    if x0 > x1 || y0 > y1 {
        return ([0, 0, 0, 0], Vec::new());
    }
    let (bw, bh) = (x1 - x0 + 1, y1 - y0 + 1);
    let mut boxed = Vec::with_capacity(bw * bh);
    for y in y0..=y1 {
        let src = y * w + x0;
        if let Some(row) = plane.get(src..src + bw) {
            boxed.extend_from_slice(row);
        }
    }
    (
        [x0 as u32, y0 as u32, bw as u32, bh as u32],
        lz4_flex::compress_prepend_size(&boxed),
    )
}

/// Bump when the record's meaning changes. Old files then hash to a different
/// name and are simply never asked for — the disposal the frame cache's
/// algorithm version performs.
///
/// Version 2 is the one whose record says what seeded the base frame
/// (docs/impl/addons.md §7).
const FORMAT_VERSION: u16 = 2;

/// `LUMROT\0` — read before anything is deserialised, so a file that is not one
/// of ours is refused rather than fed to a decoder.
const MAGIC: &[u8; 7] = b"LUMROT\0";

#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct Record {
    /// Repeated inside the file as well as in its name, so a collision or a
    /// renamed file is caught rather than believed.
    key: [u8; 32],
    width: u32,
    height: u32,
    fps: f64,
    clip_frames: u64,
    /// What seeded the base frame, when a model did (§7). Empty otherwise, and
    /// the reason this tier's version is 2.
    made_with: String,
    frames: Vec<FrameRecord>,
}

// ---------------------------------------------------------------------------
// What a sidecar may claim
// ---------------------------------------------------------------------------
//
// In plain terms: a `.lrot` file is Lumit's own writing, but it lives in a cache
// directory on an ordinary disk, and "our own writing" is a statement about
// where it came from, not about what is in it now. A file can be truncated by a
// full disk, corrupted by a failing drive, carried between machines in a project
// folder, or simply edited. Every number inside it — the raster size, the frame
// count, each box, each payload's announced length — decides an allocation, so
// every one of them is checked before it is believed.
//
// The cost of being wrong here is cheap and known: a refused sidecar is a
// re-propagation, which is exactly what happens when there is no sidecar at all.
// That is why the whole file is refused rather than salvaged.

/// The most a sidecar may weigh on disk.
///
/// A propagated run is a few tens of kilobytes a frame; a thousand-frame run is
/// tens of megabytes. 512 MiB is far past any run and still a bounded read.
pub(crate) const MAX_SIDECAR_BYTES: u64 = 512 << 20;

/// The widest or tallest matte a sidecar may claim, matching what a comp can
/// actually be.
const MAX_RASTER_SIDE: u32 = 65_536;

/// And how many pixels it may hold in total.
///
/// Both are needed, not either. A side limit alone still permits 65536 × 65536,
/// which is four gigabytes of gray8 — a number that fits a `usize` and then
/// aborts the process inside `Vec`'s own capacity check, where there is nothing
/// to catch. This is 16384 on a side, past any comp anybody composites.
const MAX_RASTER_PIXELS: u64 = 1 << 28;

/// The most frames one run may hold. A feature at 24fps is around 150,000
/// frames end to end; a single Roto brush run is a shot, not a feature.
pub(crate) const MAX_FRAME_RECORDS: usize = 1_000_000;

/// How many sidecars [`lendable`] will open in one directory, and how much they
/// may weigh together. A cache folder is not supposed to hold thousands of runs
/// for one media prefix, and if it does, lending from the first few hundred is
/// the same answer for far less work.
const MAX_LENDABLE_FILES: usize = 512;
const MAX_LENDABLE_BYTES: u64 = 4 << 30;

/// The inverse, refusing anything it cannot vouch for: wrong magic, a version
/// from the future, a body that will not parse, a body whose numbers do not
/// hold together, or — when `key` is given — a stored key that is not the one
/// asked for. Every refusal costs a re-propagation and nothing else.
pub(crate) fn decode(bytes: &[u8], key: Option<RotoKey>) -> Option<Record> {
    let body = sidecar::unframe(bytes, MAGIC, FORMAT_VERSION)?;
    // bincode reads counts out of the body and grows as it goes, so the body's
    // own length is the ceiling on what deserialising can allocate — which is
    // why the read that produced `bytes` is capped. What it cannot bound is
    // what those counts then *mean*, which is `validate`'s job.
    let record: Record = bincode::deserialize(body).ok()?;
    if !validate(&record) {
        return None;
    }
    match key {
        Some(k) if record.key != key_bytes(k) => None,
        _ => Some(record),
    }
}

pub(crate) fn record_to_run(record: Record) -> Option<RotoRun> {
    let first = record.frames.first()?.frame;
    let last = record.frames.last()?.frame;
    Some(RotoRun {
        width: record.width,
        height: record.height,
        fps: record.fps,
        clip_frames: usize::try_from(record.clip_frames).unwrap_or(usize::MAX),
        first_frame: first,
        last_frame: last,
        made_with: record.made_with,
        records: record.frames,
        warm: Mutex::new(Vec::new()),
    })
}

pub(crate) fn write_sidecar(dir: &Path, key: RotoKey, run: &RotoRun) {
    if let Some(bytes) = encode(key, run) {
        sidecar::write(dir, &key.file_name(), &bytes);
    }
}

/// Where the sidecar lives. Overridable in tests, which must never write into
/// the user's own cache folder — the shape [`crate::track`] uses.
pub(crate) fn cache_dir() -> Option<PathBuf> {
    test_cache_dir().or_else(lumit_project::roto_cache_dir)
}

#[cfg(not(test))]
fn test_cache_dir() -> Option<PathBuf> {
    None
}

#[cfg(test)]
static TEST_CACHE_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

// Process-wide rather than thread-local, because the propagation runs on a
// thread this module spawns and a thread-local would not follow it there.
#[cfg(test)]
fn test_cache_dir() -> Option<PathBuf> {
    TEST_CACHE_DIR.lock().ok().and_then(|dir| dir.clone())
}

#[cfg(test)]
pub(crate) fn set_test_cache_dir(dir: Option<PathBuf>) {
    if let Ok(mut held) = TEST_CACHE_DIR.lock() {
        *held = dir;
    }
}

/// Every propagation this session knows about, **by Roto brush instance**.
///
/// Keyed by the effect and not by the media, unlike a camera solve: two brushes
/// on one clip cut two different subjects, and the strokes that made each are
/// the effect's own.
fn runs() -> &'static RwLock<HashMap<Uuid, Arc<RotoRun>>> {
    static RUNS: OnceLock<RwLock<HashMap<Uuid, Arc<RotoRun>>>> = OnceLock::new();
    RUNS.get_or_init(|| RwLock::new(HashMap::new()))
}

struct Jobs {
    warming: crate::retained::Warming,
    running: Option<(Uuid, Arc<AtomicBool>)>,
    progress: HashMap<Uuid, Progress>,
}

fn jobs() -> &'static Mutex<Jobs> {
    static JOBS: OnceLock<Mutex<Jobs>> = OnceLock::new();
    JOBS.get_or_init(|| {
        Mutex::new(Jobs {
            warming: Default::default(),
            running: None,
            progress: HashMap::new(),
        })
    })
}

/// What has been propagated under the Roto brush instance `instance`. Cloned out
/// of the table so no lock is held while it is used.
#[must_use]
pub fn propagated(instance: Uuid) -> Option<Arc<RotoRun>> {
    crate::retained::EXPORT.read(
        |export| export.mattes.get(&instance).cloned(),
        || runs().read().ok()?.get(&instance).cloned(),
    )
}

/// The span `instance`'s matte covers, inclusive — the panel's reading and the
/// render path's passthrough test.
#[must_use]
pub fn span(instance: Uuid) -> Option<(i64, i64)> {
    let run = propagated(instance)?;
    Some((run.first_frame, run.last_frame))
}

/// Frame `frame`'s matte for `instance`, or `None` outside the propagated span
/// — where the effect renders passthrough rather than holding a neighbour.
#[must_use]
pub fn matte(instance: Uuid, frame: i64) -> Option<(u32, u32, Arc<Vec<u8>>)> {
    let run = propagated(instance)?;
    let plane = run.matte(frame)?;
    Some((run.width, run.height, plane))
}

#[must_use]
pub fn stored_chain(instance: Uuid, frame: i64) -> Option<[u8; 32]> {
    propagated(instance)?.chain(frame)
}

#[must_use]
pub fn progress(instance: Uuid) -> Option<Progress> {
    jobs().lock().ok()?.progress.get(&instance).cloned()
}

/// Put a run in the store. Public because this is how one gets in and there is
/// exactly one way — a propagation finishing, a sidecar being read back — and
/// the bridge's own tests need one without an encoder to make it with.
pub fn publish(instance: Uuid, run: RotoRun) {
    if let Ok(mut held) = runs().write() {
        held.insert(instance, Arc::new(run));
    }
}

pub fn clear() {
    discard(|_| true);
}

pub fn forget(ids: &[Uuid]) {
    let ids: std::collections::HashSet<_> = ids.iter().copied().collect();
    discard(|id| ids.contains(id));
}

#[must_use]
pub fn owned_ids(doc: &Document) -> Vec<Uuid> {
    let comps = doc.items.iter().filter_map(|item| match item {
        lumit_core::model::ProjectItem::Composition(comp) => Some(comp),
        _ => None,
    });
    comps
        .flat_map(|comp| comp.effects())
        .map(|fx| fx.id)
        .collect()
}

fn discard(closing: impl Fn(&Uuid) -> bool) {
    if let Ok(mut held) = jobs().lock() {
        held.warming.forget(&closing);
        if let Some((id, flag)) = &held.running {
            if closing(id) {
                flag.store(true, Ordering::Relaxed);
            }
        }
        held.progress.retain(|id, _| !closing(id));
    }
    if let Ok(mut held) = runs().write() {
        held.retain(|id, _| !closing(id));
    }
}

/// Build a run out of frames somebody wrote down — the test seam `publish` is
/// fed from, and the only way a matte enters the store without a media file.
#[must_use]
pub fn run_from_planes(
    width: u32,
    height: u32,
    fps: f64,
    clip_frames: usize,
    planes: &[(i64, [u8; 32], Vec<u8>)],
) -> Option<RotoRun> {
    let mut records: Vec<FrameRecord> = planes
        .iter()
        .map(|(frame, chain, plane)| {
            let (bbox, lz4) = shrink(plane, width, height);
            FrameRecord {
                frame: *frame,
                chain: *chain,
                bbox,
                lz4,
            }
        })
        .collect();
    records.sort_by_key(|r| r.frame);
    Some(RotoRun {
        width,
        height,
        fps,
        clip_frames,
        first_frame: records.first()?.frame,
        last_frame: records.last()?.frame,
        made_with: String::new(),
        records,
        warm: Mutex::new(Vec::new()),
    })
}

/// Start `job` on its own thread.
///
/// Returns as soon as the thread is spawned; the cache probe happens *there*, so
/// no caller — least of all the interface thread — ever waits on the disk
/// (docs/14 §1.1). The two refusals that can be answered without touching a
/// disk, [`RotoFailure::Offline`] and [`RotoFailure::NoBaseFrame`], are answered
/// here so a button can say why it did nothing.
pub fn request(job: RotoJob) -> Requested {
    let instance = job.instance;
    if job.key.is_none() {
        return Requested::Refused(RotoFailure::Offline);
    }
    if job.propagate && job.block.base_frame.is_none() {
        return Requested::Refused(RotoFailure::NoBaseFrame);
    }
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let Ok(mut held) = jobs().lock() else {
            return Requested::Refused(RotoFailure::Busy);
        };
        if held.running.is_some() {
            return Requested::Refused(RotoFailure::Busy);
        }
        held.running = Some((instance, Arc::clone(&cancel)));
        held.progress.insert(instance, Progress::Queued);
    }
    let spawned = crate::drawing_thread::start("lumit-roto", move || run(job, &cancel));
    if spawned.is_err() {
        // The slot was claimed above and nothing would ever release it.
        finish(instance, None, true);
        return Requested::Refused(RotoFailure::Busy);
    }
    Requested::Started
}

/// Stop `instance`'s propagation. The flag is raised and the run ends **between
/// frames**, keeping and filing every frame it had finished.
pub fn cancel(instance: Uuid) {
    let Ok(mut held) = jobs().lock() else {
        return;
    };
    if let Some((running, flag)) = &held.running {
        if *running == instance {
            flag.store(true, Ordering::Relaxed);
            return;
        }
    }
    if held.progress.get(&instance) != Some(&Progress::Done) {
        held.progress.insert(instance, Progress::Cancelled);
    }
}

/// Record a refusal [`request`] answered without ever spawning a thread, so the
/// status row can say *why* the button did nothing.
///
/// A press is an event and has nothing to poll against (the camera track's §5c
/// first deviation), so the reason has to be left somewhere the next status read
/// will find it. This is that somewhere, and it is the same map every other
/// reading comes out of.
pub fn note_refusal(instance: Uuid, failure: RotoFailure) {
    report(instance, Progress::Failed(failure));
}

mod worker;
use worker::*;
pub(crate) fn run(job: RotoJob, cancel: &AtomicBool) {
    worker::run(job, cancel);
}

pub struct MediaRgba {
    decoder: lumit_media::decode::VideoDecoder,
    frames: usize,
    width: u32,
    height: u32,
    fps: f64,
}

impl MediaRgba {
    /// Open `path` for propagation. Costs a frame-index build the first time the
    /// file is seen, which is why this is called on the propagation thread.
    #[must_use]
    pub fn open(path: &lumit_media::sequence::MediaSource) -> Option<Self> {
        let video = crate::media_index::probe(path).ok()?.video?;
        let index = crate::media_index::load_or_build_index(path).ok()?;
        let frames = index.frame_count();
        let decoder = lumit_media::decode::VideoDecoder::open(path, index).ok()?;
        Some(MediaRgba {
            decoder,
            frames,
            width: video.width,
            height: video.height,
            fps: video.fps(),
        })
    }
}

impl RotoFrames for MediaRgba {
    fn info(&self) -> (usize, u32, u32, f64) {
        (self.frames, self.width, self.height, self.fps)
    }

    fn rgba(&mut self, n: usize) -> Option<Vec<u8>> {
        // **The source's own raster, never a preview tier**: a stroke is
        // in source pixels and a matte describes the file's frames.
        let frame = self.decoder.frame_rgba(n, None).ok()?.narrowed();
        (frame.width == self.width && frame.height == self.height).then_some(frame.rgba)
    }
}

#[must_use]
pub fn job_for(
    fx: &EffectInstance,
    path: impl Into<lumit_media::sequence::MediaSource>,
    fingerprint: &Fingerprint,
    propagate: bool,
) -> Option<RotoJob> {
    let path: lumit_media::sequence::MediaSource = path.into();
    let block = fx.roto.clone().unwrap_or_default();
    let mut settings = RotoSettings::of(fx);
    // Which pack would seed this run, taken here rather than in the document,
    // because it is a fact about the machine (docs/impl/addons.md §7). It
    // reaches both hashes through `RotoSettings::feed`, and that is the whole
    // fence round `lendable`, which reads every sidecar of the same media and
    // trusts the chain hash alone: without it a run seeded by one pack would
    // lend its frames to a run seeded by another.
    if settings.segments() {
        settings.identity = lumit_ml::segment::installed_identity().unwrap_or_default();
    }
    Some(RotoJob {
        instance: fx.id,
        key: Some(RotoKey::new(fingerprint, &block, settings)),
        settings,
        block,
        open: Box::new(move || MediaRgba::open(&path).map(|f| Box::new(f) as Box<dyn RotoFrames>)),
        model: Box::new(open_segment),
        propagate,
        stop_after: None,
        range: None,
    })
}

/// [`job_for`] for a brush on a **Precomp** layer: the nested comp `comp` is
/// what is cut, and its frames are rendered rather than decoded.
///
/// At the comp's own size, because a stroke is in the layer's own pixels and
/// those are the nested comp's.
#[must_use]
pub fn job_for_comp(
    fx: &EffectInstance,
    doc: Arc<Document>,
    comp: Uuid,
    propagate: bool,
) -> RotoJob {
    let id = doc.id;
    RotoJob {
        open: Box::new(move || {
            crate::track::CompLuma::open_at(doc, comp, 1.0)
                .map(|f| Box::new(f) as Box<dyn RotoFrames>)
        }),
        propagate,
        ..warm_job_for_comp(fx, id, comp)
    }
}

mod warm;
use warm::warm_job_for_comp;

/// Every cached run a document could be holding, as warm-pass jobs: one per
/// enabled Roto brush on a footage layer whose media has a fingerprint or on a
/// Precomp layer, and one per brush box in a node graph, against the footage
/// its picture comes from.
///
/// One job per **instance**, because that is what a run is filed under. A
/// footage item with no fingerprint or no resolved path is skipped: it is
/// offline, and there is nothing to name a run with.
#[must_use]
pub fn warm_jobs(doc: &Document) -> Vec<RotoJob> {
    let source_of = |media: Uuid| {
        let footage = doc.items.iter().find_map(|i| match i {
            lumit_core::model::ProjectItem::Footage(f) if f.id == media => Some(f),
            _ => None,
        })?;
        let fingerprint = footage.media.fingerprint.as_ref()?;
        (!footage.media.absolute_path.is_empty()).then(|| {
            let path = PathBuf::from(&footage.media.absolute_path);
            crate::source::analysed(footage, path, fingerprint)
        })
    };
    let stroked = |fx: &EffectInstance| !fx.roto.as_ref().is_none_or(RotoBlock::is_empty);
    let mut out = Vec::new();
    for item in &doc.items {
        let lumit_core::model::ProjectItem::Composition(comp) = item else {
            continue;
        };
        for (source, effects) in comp.layers.iter().flat_map(sources::shown_by) {
            let mut found = brushes(effects).filter(|fx| stroked(fx)).peekable();
            let media = match source {
                _ if found.peek().is_none() => continue,
                ClipSource::Footage(media) => media,
                ClipSource::Comp(nested) => {
                    out.extend(found.map(|fx| warm_job_for_comp(fx, doc.id, nested)));
                    continue;
                }
                ClipSource::Solid(_) | ClipSource::Adjustment => continue,
            };
            if let Some((path, fingerprint)) = source_of(media) {
                let job = |fx| job_for(fx, path.clone(), &fingerprint, false);
                out.extend(found.filter_map(job));
            }
        }
        for (fx, _, media) in comp.graph.iter().flat_map(|g| g.analysis_boxes()) {
            if fx.effect.match_name != lumit_core::roto::ROTO_BRUSH || !stroked(fx) {
                continue;
            }
            if let Some((path, fingerprint)) = source_of(media) {
                out.extend(job_for(fx, path, &fingerprint, false));
            }
        }
    }
    out
}

/// Read every one of `jobs` back out of the sidecar, on one thread, filling the
/// store with whatever is already there. What opening a project does.
///
/// **Not [`request`], deliberately** — `request` owns the one-at-a-time slot, so
/// warming the second brush of a project would answer `Busy` and simply not
/// happen. A warm pass is a file read per brush and nothing else.
pub fn warm(jobs: Vec<RotoJob>) {
    worker::warm(jobs);
}

pub(crate) mod filed;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
