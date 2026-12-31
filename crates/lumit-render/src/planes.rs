//! The planes analysis job, the `planes/` sidecar, and the store the render
//! path reads (docs/impl/addons.md §6.1, §7, §9).
//!
//! # In plain terms
//!
//! A model reads the shot one frame at a time and hands back a plane: how far
//! away every pixel is, or how much of each pixel is the subject. **Analyse** is
//! what runs it over the whole clip, and this file is the whole of that: the
//! work, where it happens, where its answers are kept, and what happens when
//! somebody stops it half way.
//!
//! **It happens somewhere else.** One analysis at a time, on a thread spawned
//! for it and named `lumit-planes`. Its own slot, separate from the tracker's
//! and the Roto brush's, and the reason is a different one: those two exist
//! because a disk-bound job halves another on the same drive, and this one is
//! graphics-bound and contends with the compositor's own device instead. Two
//! model runs on one card halve each other just as surely, so one slot serves
//! every model job and a second ask is answered `Busy` rather than queued.
//!
//! **The model is opened here and dropped here.** A model run is an FFI call
//! that may hold the GPU, so the model is owned by the analysis thread and
//! never put behind a shared lock (docs/14 §1.3); the job drops it the moment
//! the run ends, so nothing is held between analyses. A warm pass never opens
//! one at all: it reads the sidecar and stops.
//!
//! **It can be stopped, and stopping keeps what it had.** The Roto brush's
//! stance, for its reason: every frame reached is correct and correctly named,
//! so they are written, the span says how far it got, and a later Analyse
//! carries on from the sidecar rather than starting again. That last part
//! holds wherever the model reads each frame on its own; one that carries its
//! state from frame to frame starts again, and says so.
//!
//! **It refuses rather than pretends.** No runtime installed; no pack for the
//! task; a model that will not run; one at a time; media that will not open.
//! Every one is a refusal and none is a fault, and while one stands the effect
//! wears a calm badge and renders identity.
//!
//! # What the store hands back
//!
//! A [`PlaneRun`] per **effect instance**, not per media: two Depth effects on
//! one clip at two model settings are two answers, and only one of them is any
//! given instance's. The render path asks for one frame's plane, gets the bytes
//! back through a small decompressed-frame cache, and holds no lock while it
//! uses them.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use lumit_core::model::{Document, EffectInstance, Fingerprint};
use lumit_core::planes::{sources, PlaneTask, TIER_VERSION};
use lumit_core::sequence::ClipSource;
use uuid::Uuid;

use crate::frames::RotoFrames;
use crate::sidecar;
mod models;
use models::{depth_family, matte_arch, open_model};
mod records;
pub(crate) use records::decode_any;
use records::{content_of, decode, encode, expand, plane_out, read_sidecar, record_of};
mod keys;
mod worker;
use folder::Folder;
use worker::{finish, report};

pub(crate) fn run(job: PlaneJob, cancel: &AtomicBool) {
    worker::run(job, cancel);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum PlaneKind {
    /// How far away every pixel is: one little-endian `u16` per pixel, nearer
    /// larger, scaled to the frame's own range.
    Depth,
    /// How much of each pixel is the subject: one gray8 byte per pixel.
    Matte,
}

impl PlaneKind {
    #[must_use]
    pub fn stride(self) -> usize {
        match self {
            PlaneKind::Depth => 2,
            PlaneKind::Matte => 1,
        }
    }
}

/// The settings that change what a plane **is**, read off an instance and the
/// machine together.
///
/// `Copy` and `Eq` for [`AnalysisSettings`](crate::track::AnalysisSettings)'s
/// reason, and that is why the model is a thirty-two byte identity and a small
/// code rather than its name: a `String` here would break both (§13).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaneSettings {
    pub task: PlaneTask,
    /// Which architecture, as the effect's own model Choice index.
    pub arch: u32,
    /// Which pack, and which version of it, from the manifest's own digest
    /// (§7). The pack the effect's own Model row names, not whichever one does
    /// the task: two packs do matting, and a name made from the other one's
    /// digest would not move when the chosen pack is updated. Zeros when
    /// nothing is installed, which is a run that will refuse before it starts.
    pub identity: [u8; 32],
    /// Which provider ran it, as a small code: an answer made on one and
    /// served for another is the thing §7 exists to stop.
    pub provider: u32,
    /// The rows of the effect that change the answer and not the look. Today
    /// only Robust Video Matting's detail row, which is how much of the frame
    /// it works at.
    pub downsample: u32,
}

#[must_use]
pub fn ml_task(task: PlaneTask) -> lumit_ml::manifest::Task {
    match task {
        PlaneTask::Depth => lumit_ml::manifest::Task::Depth,
        PlaneTask::Matte => lumit_ml::manifest::Task::Matte,
    }
}

/// Which provider a plane made now is made by, as a code the settings can
/// carry. A word would break their `Copy` and `Eq`.
///
/// The provider that **ran**, once a session has been opened on this machine,
/// and the one the platform asks for first before that (§7): an answer made on
/// the processor because the accelerator would not register is never served
/// under the accelerator's name.
fn provider_code(provider: &str) -> u32 {
    match provider {
        "DirectML" => 1,
        "CoreML" => 2,
        "CUDA" => 3,
        "Vulkan" => 4,
        _ => 0,
    }
}

/// What names one analysis's file: the media's own content, and everything the
/// settings cover.
///
/// Two halves rather than one hash, in the Roto brush's shape and for its
/// reason: the **media prefix** can be enumerated, so a run under new settings
/// can still find what an earlier one left beside it. Filed under the effect
/// instance in the store, and under this in the folder, so two projects on the
/// same rushes with the same settings find the same file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PlaneKey {
    media: [u8; 16],
    run: [u8; 16],
    /// The frames are a comp's, rendered, and not a file's. Nothing in the
    /// name says what that comp looked like when it was read, so pressing
    /// Analyse reads it again rather than believing the file from last time.
    rendered: Option<([u8; 16], Uuid)>,
}

/// Bump when a record's meaning changes. Old files then hash to a different
/// name and are simply never asked for. Two, because a record now keeps the box
/// its bytes cover rather than always the whole plane.
const FORMAT_VERSION: u16 = 2;

/// `LUMPLN\0` - read before anything is deserialised, so a file that is not one
/// of ours is refused rather than fed to a decoder.
const MAGIC: &[u8; 7] = b"LUMPLN\0";

pub struct PlaneJob {
    /// The **effect instance** the answer is filed under, and what
    /// [`progress`] is read by.
    pub instance: Uuid,
    /// What the sidecar calls it, or `None` for a source with no fingerprint,
    /// which is refused before a thread is spawned.
    pub key: Option<PlaneKey>,
    pub settings: PlaneSettings,
    /// Opens the frames, **on the worker thread**.
    pub open: Box<dyn FnOnce() -> Option<Box<dyn RotoFrames>> + Send>,
    /// `false` asks only for a cache hit: the warm pass a project open makes,
    /// which must never start a model nobody asked for.
    pub analyse: bool,
    /// Whether this job holds the tier's one-at-a-time slot, and may therefore
    /// give it back. Set by [`request`], which is the only thing that claims
    /// it; a warm pass runs beside whatever is analysing and carries the same
    /// instance ids out of the file, so one handing the slot back would let a
    /// second model job start on the same card (§9).
    pub owns_slot: bool,
    pub stop_after: Option<i64>,
    /// The source frames to read, first and last, or `None` for all of them:
    /// the effect's Frames row, mapped onto the source by whoever pressed.
    pub range: Option<(i64, i64)>,
    /// The effect's **Save to folder** row: where each plane is also written
    /// as a PNG, and read back from before a model is asked for it.
    pub folder: Option<PathBuf>,
}

/// How far an analysis has got. Read, never subscribed to - the interface
/// samples it as it repaints, exactly as it samples the cache bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Progress {
    Queued,
    Solving {
        done: usize,
        total: usize,
    },
    Done,
    /// Stopped between frames. **The finished prefix was kept.**
    Cancelled,
    Failed(PlaneFailure),
}

/// Why an analysis produced no planes. Every variant is a refusal rather than a
/// fault, and the enum is **closed** with no free text in it, so the bridge
/// hands the interface a reason rather than an English sentence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PlaneFailure {
    #[error("no model runtime is installed")]
    RuntimeMissing,
    #[error("the model runtime would not load")]
    RuntimeFailed,
    #[error("no model pack is installed for this task")]
    PackMissing,
    #[error("the model would not run")]
    ModelFailed,
    #[error("another analysis is running")]
    Busy,
    #[error("the media could not be read")]
    Unreadable,
    #[error("the media has no frames to read")]
    NoFrames,
    #[error("cancelled")]
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Requested {
    Started,
    Refused(PlaneFailure),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaneOut {
    pub width: u32,
    pub height: u32,
    pub kind: PlaneKind,
    /// The plane itself, [`PlaneKind::stride`] bytes a pixel, row-major. A
    /// depth plane's pairs are little-endian.
    pub data: Vec<u8>,
}

/// A model, as this job uses one.
///
/// A trait and not the concrete type, so the whole job - the loop, the
/// progress, the cancel, the records, the sidecar - is tested on every machine
/// with a model the test wrote down, and none of it waits on a runtime nobody
/// installed on a CI runner. The real one is [`open_model`].
pub trait PlaneModel {
    fn run(&mut self, rgba: &[u8], w: u32, h: u32) -> Result<PlaneOut, PlaneFailure>;
    /// What made these planes, for the record's provenance (§7): the provider
    /// first, then the pack and the runtime. The provider is read back off the
    /// front of it by [`PlaneRun::provider`].
    fn made_with(&self) -> String;
}

/// Why an instance's model cannot run on this machine, or `None` when it can.
///
/// Asked before a job is spawned, so a press can say why it did nothing, and
/// asked again by the badge, so the effect says the same thing sitting still.
/// Nothing here opens a model: it reads the installed-packs snapshot, which is
/// what the Addons page writes and the frame key reads.
#[must_use]
pub fn refusal_for(fx: &EffectInstance) -> Option<PlaneFailure> {
    let task = lumit_core::planes::task_of(fx)?;
    if matches!(
        lumit_ml::runtime::status(),
        lumit_ml::runtime::RuntimeStatus::Missing
    ) {
        return Some(PlaneFailure::RuntimeMissing);
    }
    let rows = lumit_core::planes::PlaneSettings::of(fx);
    let installed = match task {
        PlaneTask::Depth => lumit_ml::depth::installed(depth_family(rows.model)),
        // Asked of the family the Model row names: the other one is no substitute.
        PlaneTask::Matte => lumit_ml::matte::installed(matte_arch(rows.model)),
    };
    (!installed).then_some(PlaneFailure::PackMissing)
}

/// What an instance is missing, as the badge's detail slot wants it, or `None`
/// when the machine can run its model.
///
/// The one place a name is put to a missing addon. The runtime has one name;
/// a pack is named by the effect's own model row, because that is the pack the
/// user asked for and the store cannot name one it has not got.
#[must_use]
pub fn addon_missing(fx: &EffectInstance) -> Option<String> {
    match refusal_for(fx)? {
        PlaneFailure::RuntimeMissing => Some(lumit_ml::runtime::RUNTIME_ID.to_owned()),
        _ => {
            let rows = lumit_core::planes::PlaneSettings::of(fx);
            Some(
                match lumit_core::planes::task_of(fx)? {
                    PlaneTask::Depth => lumit_core::fx::effects::depth::model_pack(rows.model),
                    PlaneTask::Matte => {
                        lumit_core::fx::effects::remove_background::model_pack(rows.model)
                    }
                }
                .to_owned(),
            )
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct FrameRecord {
    frame: i64,
    kind: PlaneKind,
    /// The plane's own raster, which is the **model's** rather than the
    /// frame's: a depth model answers at a few hundred pixels on the long side
    /// and produced nothing finer, so growing it here would be inventing detail
    /// and then storing it. The draw resamples on the card.
    width: u32,
    height: u32,
    /// `(x, y, width, height)` of the part of the plane the bytes below cover.
    /// Everything outside it is nought.
    bbox: [u32; 4],
    /// The plane inside the box, LZ4. A depth plane is smooth over most of a
    /// frame and a matte is mostly runs of nothing and everything, so this is a
    /// small fraction of the raw bytes either way.
    lz4: Vec<u8>,
}

#[derive(Debug)]
pub struct PlaneRun {
    pub fps: f64,
    pub clip_frames: usize,
    /// The span actually analysed, inclusive. Outside it the effect is a
    /// passthrough - never a held neighbouring plane.
    pub first_frame: i64,
    pub last_frame: i64,
    /// What made these planes (§7): the provider, the pack and its hash, and
    /// the runtime version, written when the run was made and read back
    /// whenever it is.
    pub made_with: String,
    /// A short name for what this run holds, over every record in it.
    ///
    /// Carried down to the draw, so the frame a plane was drawn into and the
    /// texture it was uploaded as both know which analysis made the bytes they
    /// hold: nothing else in a frame's name moves when an analysis lands, and
    /// a frame banked before one would be served back with no depth in it
    /// forever (§13). Taken off the records rather than counted, because the
    /// disk tier keeps a frame's name across restarts and a number counted in
    /// one run of the application means nothing in the next.
    pub content: u64,
    /// Ascending by frame, so a lookup is a binary search.
    records: Vec<FrameRecord>,
    /// The last few planes decompressed, so scrubbing one region does not
    /// re-inflate a plane per repaint. A four-entry ring walked linearly, which
    /// is an LRU at this size; the lock is held for a `Vec` scan and never
    /// across a decompression that misses.
    warm: Mutex<Vec<(i64, Arc<Vec<u8>>)>>,
    fit: OnceLock<Vec<[f32; 2]>>,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct Record {
    /// Repeated inside the file as well as in its name, so a collision or a
    /// renamed file is caught rather than believed.
    key: [u8; 32],
    fps: f64,
    clip_frames: u64,
    made_with: String,
    frames: Vec<FrameRecord>,
}

pub(crate) fn record_to_run(record: Record) -> Option<PlaneRun> {
    let first = record.frames.first()?.frame;
    let last = record.frames.last()?.frame;
    Some(PlaneRun {
        fps: record.fps,
        clip_frames: usize::try_from(record.clip_frames).unwrap_or(usize::MAX),
        first_frame: first,
        last_frame: last,
        content: content_of(&record.frames, &record.made_with),
        made_with: record.made_with,
        records: record.frames,
        warm: Mutex::new(Vec::new()),
        fit: OnceLock::new(),
    })
}

pub(crate) fn write_sidecar(dir: &Path, key: PlaneKey, run: &PlaneRun) {
    if let Some(bytes) = encode(key, run) {
        sidecar::write(dir, &key.file_name(), &bytes);
    }
}

fn folder_of(fx: &EffectInstance) -> Option<PathBuf> {
    match fx.param("folder") {
        Some(lumit_core::model::EffectValue::File(file)) => {
            let folder = file.path_at(0.0).map(PathBuf::from);
            folder.filter(|folder| folder.is_absolute())
        }
        _ => None,
    }
}

/// Where the sidecar lives. Overridable in tests, which must never write into
/// the user's own cache folder - the shape [`crate::track`] and [`crate::roto`]
/// both use, and process-wide rather than per thread because the analysis runs
/// on a thread this module spawns.
pub(crate) fn cache_dir() -> Option<PathBuf> {
    test_cache_dir().or_else(lumit_project::planes_cache_dir)
}

#[cfg(not(test))]
fn test_cache_dir() -> Option<PathBuf> {
    None
}

#[cfg(test)]
static TEST_CACHE_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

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

fn runs() -> &'static RwLock<HashMap<Uuid, Arc<PlaneRun>>> {
    static RUNS: OnceLock<RwLock<HashMap<Uuid, Arc<PlaneRun>>>> = OnceLock::new();
    RUNS.get_or_init(|| RwLock::new(HashMap::new()))
}

struct Jobs {
    warming: crate::retained::Warming,
    running: Option<(Uuid, Arc<AtomicBool>)>,
    progress: HashMap<Uuid, Progress>,
}

/// This tier's own slot, separate from the tracker's and the Roto brush's. The
/// module note says why it is one slot for every analysis a model reads.
///
/// The Roto brush's segmentation deliberately does not take it: that is one
/// encode and one decode at the head of a propagation, and refusing a whole
/// shot over 77 ms of contention would cost minutes to save milliseconds
/// (docs/impl/addons.md §9).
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

/// What has been analysed under the effect instance `instance`. Cloned out of
/// the table so no lock is held while it is used.
#[must_use]
pub fn analysed(instance: Uuid) -> Option<Arc<PlaneRun>> {
    crate::retained::EXPORT.read(
        |export| export.planes.get(&instance).cloned(),
        || runs().read().ok()?.get(&instance).cloned(),
    )
}

#[must_use]
pub fn span(instance: Uuid) -> Option<(i64, i64)> {
    let run = analysed(instance)?;
    Some((run.first_frame, run.last_frame))
}

/// One frame's plane as the draw builder takes it: the model's own raster,
/// what kind of plane it is, the bytes, and the name of the run they came
/// out of.
pub type PlaneRead = (u32, u32, PlaneKind, Arc<Vec<u8>>, u64);

/// Frame `frame`'s plane for `instance`, and the name of the run it came out
/// of, or `None` outside the analysed span, where the effect renders
/// passthrough rather than holding a neighbour.
///
/// The name comes off the same run the bytes did, so a publish landing between
/// the two readings cannot label one analysis's plane with another's name.
#[must_use]
pub fn plane(instance: Uuid, frame: i64) -> Option<PlaneRead> {
    let run = analysed(instance)?;
    let (width, height, kind, data) = run.plane(frame)?;
    Some((width, height, kind, data, run.content))
}

/// What `instance`'s analysis holds, as one number, or `None` when there is no
/// run for it at all.
///
/// This is what the frame key folds in (`crate::cache`'s stamper), because an
/// analysis landing moves nothing else in a frame's name: the document is
/// untouched and the installed pack is the one it always was, so without it
/// every frame banked before the run would be served back with no depth in it
/// (§13's "the frame key is the easiest thing to forget"). Read out from under
/// the guard as a number, so nothing is cloned to answer it.
#[must_use]
pub fn content(instance: Uuid) -> Option<u64> {
    crate::retained::EXPORT.read(
        |export| Some(export.planes.get(&instance)?.content),
        || Some(runs().read().ok()?.get(&instance)?.content),
    )
}

#[must_use]
pub fn progress(instance: Uuid) -> Option<Progress> {
    jobs().lock().ok()?.progress.get(&instance).cloned()
}

pub fn publish(instance: Uuid, run: impl Into<Arc<PlaneRun>>) {
    let run = run.into();
    run.fit.get_or_init(|| steady::fit(&run.records));
    if let Ok(mut held) = runs().write() {
        held.insert(instance, run);
    }
}

pub fn clear() {
    discard(|_| true);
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

/// Forget the runs and readings stored under `ids`, and no others. What closing
/// a project does with its own instances (see [`owned_ids`]), since the store is
/// shared by every project in the process. The sidecar is untouched, so
/// reopening reads them straight back.
pub fn forget(ids: &[Uuid]) {
    let ids: std::collections::HashSet<_> = ids.iter().copied().collect();
    discard(|id| ids.contains(id));
}

/// Every id a document's planes are stored under: its planes-tier effect
/// instances, on a layer, on a clip or in a node graph, enabled or not.
#[must_use]
pub fn owned_ids(doc: &Document) -> Vec<Uuid> {
    let mut ids = Vec::new();
    for item in &doc.items {
        let lumit_core::model::ProjectItem::Composition(comp) = item else {
            continue;
        };
        ids.extend(
            comp.effects()
                .filter(|e| lumit_core::planes::task_of(e).is_some())
                .map(|e| e.id),
        );
    }
    ids
}

/// Build a run out of planes somebody wrote down - the test seam [`publish`] is
/// fed from, and the only way a plane enters the store without a model.
#[must_use]
pub fn run_from_planes(
    fps: f64,
    clip_frames: usize,
    made_with: &str,
    planes: &[(i64, PlaneOut)],
) -> Option<PlaneRun> {
    let mut records: Vec<FrameRecord> = planes
        .iter()
        .map(|(frame, out)| record_of(*frame, out))
        .collect();
    records.sort_by_key(|r| r.frame);
    Some(PlaneRun {
        fps,
        clip_frames,
        first_frame: records.first()?.frame,
        last_frame: records.last()?.frame,
        made_with: made_with.to_owned(),
        content: content_of(&records, made_with),
        records,
        warm: Mutex::new(Vec::new()),
        fit: OnceLock::new(),
    })
}

/// Start `job` on its own thread.
///
/// Returns as soon as the thread is spawned; the cache probe and the model both
/// happen *there*, so no caller - least of all the interface thread - ever waits
/// on the disk or on a graph compile (docs/14 §1.1).
pub fn request(mut job: PlaneJob) -> Requested {
    let instance = job.instance;
    if job.key.is_none() {
        return Requested::Refused(PlaneFailure::Unreadable);
    }
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let Ok(mut held) = jobs().lock() else {
            return Requested::Refused(PlaneFailure::Busy);
        };
        if held.running.is_some() {
            return Requested::Refused(PlaneFailure::Busy);
        }
        held.running = Some((instance, Arc::clone(&cancel)));
        held.progress.insert(instance, Progress::Queued);
    }
    // Claimed just above, so this job and no other may give it back.
    job.owns_slot = true;
    let spawned = crate::drawing_thread::start("lumit-planes", move || run(job, &cancel));
    if spawned.is_err() {
        // The slot was claimed above and nothing would ever release it.
        finish(instance, None, true);
        return Requested::Refused(PlaneFailure::Busy);
    }
    Requested::Started
}

/// Stop `instance`'s analysis. The flag is raised and the run ends **between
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

/// Record a refusal answered without ever spawning a thread, so the status row
/// can say *why* the button did nothing. A press is an event and has nothing to
/// poll against, so the reason is left where the next status read will find it.
pub fn note_refusal(instance: Uuid, failure: PlaneFailure) {
    if let Ok(mut held) = jobs().lock() {
        if held.running.as_ref().is_none_or(|(id, _)| *id != instance) {
            held.progress.insert(instance, Progress::Failed(failure));
        }
    }
}

/// Whether a run's frames can be carried on from where a cancelled one
/// stopped.
///
/// Asked of the model rather than of the task, because the two matte models
/// answer it differently. Depth and BiRefNet read each frame on its own, so a
/// kept prefix is exactly what a fresh run would have made of those frames.
/// Robust Video Matting carries its state from frame to frame and the record
/// does not keep it, so a resume there is a fresh run that copies nothing
/// (§13's "Robust Video Matting is a sequence, not a set").
fn resumes(settings: PlaneSettings) -> bool {
    match settings.task {
        PlaneTask::Depth => true,
        PlaneTask::Matte => !matches!(matte_arch(settings.arch), lumit_ml::matte::MatteArch::Rvm),
    }
}

/// Decode, read, record. The whole cost of an analysis.
///
/// Separated from [`run`] so the engine tests can drive it directly with a
/// model they wrote down and a deterministic progress log, rather than racing a
/// thread to observe one. Answers `(the run, whether it was cancelled)`: a
/// cancelled run is an answer, not an error.
///
/// **Cancellation is once per frame** (§9). A single model run of one frame is
/// not interruptible and the note says so rather than implying finer.
///
/// `resume` is what a cancelled run of this same key left behind, and the read
/// starts after the last frame of it: those frames are correct and correctly
/// named, so reading them again would spend the same minutes reaching the same
/// place. `None` reads the clip from its first frame, which is what a model
/// that carries its state between frames always does ([`resumes`]).
pub fn analyse(
    job: PlaneJob,
    resume: Option<PlaneRun>,
    model: &mut dyn PlaneModel,
    cancel: &AtomicBool,
    report: &dyn Fn(Progress),
) -> Result<(PlaneRun, Option<PlaneFailure>), PlaneFailure> {
    let mut frames = (job.open)().ok_or(PlaneFailure::Unreadable)?;
    let (count, width, height, fps) = frames.info();
    if count == 0 || width == 0 || height == 0 {
        return Err(PlaneFailure::NoFrames);
    }
    let last_index = i64::try_from(count.saturating_sub(1)).unwrap_or(i64::MAX);
    let stop = job.stop_after.map(|f| f.clamp(0, last_index));
    let (first, last) = job.range.map_or((0, last_index), |(a, b)| {
        (a.clamp(0, last_index), b.clamp(0, last_index))
    });

    let made_with = model.made_with();
    // Frames another runtime made are not this run's to keep (§7).
    let kept = resume.filter(|run| run.made_with == made_with);
    let mut kept = kept.map_or_else(Vec::new, |run| run.records);
    // A model that carries its state from frame to frame starts afresh (§13).
    let mut records = match resumes(job.settings) {
        true => std::mem::take(&mut kept),
        false => Vec::new(),
    };
    // Every frame of the span the kept records do not already answer.
    let todo: Vec<i64> = (first..=last)
        .filter(|f| records.binary_search_by_key(f, |r| r.frame).is_err())
        .collect();
    if !todo.is_empty() {
        report(Progress::Solving {
            done: 0,
            total: todo.len(),
        });
    }
    // A model that carries its state between frames must see every frame in
    // order, so a frame from the folder would break the chain after it.
    let folder = job.folder.as_deref().map(|dir| Folder::new(dir, job.key));
    let reads_folder = folder.as_ref().filter(|_| resumes(job.settings));
    records.reserve(todo.len());
    let mut ended = None;
    for (n, &at) in todo.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            ended = Some(PlaneFailure::Cancelled);
            break;
        }
        let out = match reads_folder.and_then(|dir| dir.read(job.settings.task, at)) {
            Some(out) => out,
            None => {
                let Some(rgba) = frames.rgba(usize::try_from(at).unwrap_or(usize::MAX)) else {
                    ended = Some(PlaneFailure::Unreadable);
                    break;
                };
                let out = model.run(&rgba, width, height);
                let Ok(out) = out.inspect_err(|why| ended = Some(*why)) else {
                    break;
                };
                if let Some(dir) = &folder {
                    dir.write(&out, at);
                }
                out
            }
        };
        records.push(record_of(at, &out));
        report(Progress::Solving {
            done: n + 1,
            total: todo.len(),
        });
        if stop == Some(at) {
            break;
        }
    }
    records.sort_by_key(|r| r.frame);
    // Frames kept from the cache that the folder has not got yet, so the
    // sequence covers the whole span whichever way each frame was found.
    if let Some(dir) = folder {
        for record in records.iter().filter(|r| (first..=last).contains(&r.frame)) {
            if !dir.holds(record.kind, record.frame) {
                dir.write(&plane_out(record), record.frame);
            }
        }
    }
    if records.is_empty() {
        return Err(ended.unwrap_or(PlaneFailure::NoFrames));
    }
    // The file is shared by every layer of this clip, so it keeps their frames.
    kept.retain(|r| records.binary_search_by_key(&r.frame, |n| n.frame).is_err());
    records.append(&mut kept);
    records.sort_by_key(|r| r.frame);

    let first_frame = records.first().map_or(0, |r| r.frame);
    let last_frame = records.last().map_or(0, |r| r.frame);
    Ok((
        PlaneRun {
            fps,
            clip_frames: count,
            first_frame,
            last_frame,
            content: content_of(&records, &made_with),
            made_with,
            records,
            warm: Mutex::new(Vec::new()),
            fit: OnceLock::new(),
        },
        ended,
    ))
}

#[must_use]
pub fn job_for(
    fx: &EffectInstance,
    path: impl Into<lumit_media::sequence::MediaSource>,
    fingerprint: &Fingerprint,
    analyse: bool,
) -> Option<PlaneJob> {
    let path: lumit_media::sequence::MediaSource = path.into();
    let settings = PlaneSettings::of(fx)?;
    Some(PlaneJob {
        instance: fx.id,
        key: Some(PlaneKey::new(fingerprint, settings)),
        settings,
        open: Box::new(move || {
            crate::roto::MediaRgba::open(&path).map(|f| Box::new(f) as Box<dyn RotoFrames>)
        }),
        analyse,
        // Claimed by `request` and by nothing else, so a job made here starts
        // out holding nothing.
        owns_slot: false,
        stop_after: None,
        range: None,
        folder: folder_of(fx),
    })
}

/// [`job_for`] for an instance on a **Precomp** layer: the nested comp `comp`
/// is what the model reads, and its frames are rendered rather than decoded.
///
/// At the comp's own size, since a matte is kept at the raster it was read at.
/// `None` when it is not a planes-tier effect.
#[must_use]
pub fn job_for_comp(
    fx: &EffectInstance,
    doc: Arc<Document>,
    comp: Uuid,
    analyse: bool,
) -> Option<PlaneJob> {
    let id = doc.id;
    Some(PlaneJob {
        open: Box::new(move || {
            crate::track::CompLuma::open_at(doc, comp, 1.0)
                .map(|f| Box::new(f) as Box<dyn RotoFrames>)
        }),
        analyse,
        ..warm_job_for_comp(fx, id, comp)?
    })
}

/// The warm pass's half of [`job_for_comp`]: the name of the file and nothing
/// to open, since a warm pass reads a sidecar and never a frame.
fn warm_job_for_comp(fx: &EffectInstance, doc: Uuid, comp: Uuid) -> Option<PlaneJob> {
    let settings = PlaneSettings::of(fx)?;
    Some(PlaneJob {
        instance: fx.id,
        key: Some(PlaneKey::rendered(doc, fx.id, comp, settings)),
        settings,
        open: Box::new(|| None),
        analyse: false,
        owns_slot: false,
        stop_after: None,
        range: None,
        folder: folder_of(fx),
    })
}

/// Every cached run a document could be holding, as warm-pass jobs: one per
/// enabled planes-tier effect on a footage layer whose media has a fingerprint
/// or on a Precomp layer, and one per such box in a node graph, against the
/// footage its picture comes from.
#[must_use]
pub fn warm_jobs(doc: &Document) -> Vec<PlaneJob> {
    // Where a footage item's file is and what names it, or `None` while it is
    // offline: there is nothing to name a run with.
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
    let mut out = Vec::new();
    for item in &doc.items {
        let lumit_core::model::ProjectItem::Composition(comp) = item else {
            continue;
        };
        for (source, effects) in comp.layers.iter().flat_map(sources::shown_by) {
            let mut found = lumit_core::planes::analyses(effects).peekable();
            let media = match source {
                _ if found.peek().is_none() => continue,
                ClipSource::Footage(media) => media,
                ClipSource::Comp(nested) => {
                    out.extend(found.filter_map(|fx| warm_job_for_comp(fx, doc.id, nested)));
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
            if let Some((path, fingerprint)) = source_of(media) {
                // `None` for a Roto brush, which is the roto store's to warm.
                out.extend(job_for(fx, path, &fingerprint, false));
            }
        }
    }
    out
}

/// Read every one of `jobs` back out of the sidecar, on one thread, filling the
/// store with whatever is already there. What opening a project does.
///
/// **Not [`request`], deliberately** - `request` owns the one-at-a-time slot, so
/// warming the second effect of a project would answer `Busy` and simply not
/// happen. A warm pass is a file read per instance and opens no model at all.
pub fn warm(jobs: Vec<PlaneJob>) {
    if jobs.is_empty() {
        return;
    }
    let Ok(pending) = self::jobs().lock().map(|mut held| {
        jobs.into_iter()
            .map(|job| {
                let flag = held.warming.register(job.instance);
                (job, flag)
            })
            .collect::<Vec<_>>()
    }) else {
        return;
    };
    let _ = std::thread::Builder::new()
        .name("lumit-planes-warm".into())
        .spawn(move || {
            for (mut job, flag) in pending {
                let running = || self::jobs().lock().ok()?.running.clone();
                if !crate::retained::settled(job.instance, &flag, running) {
                    continue;
                }
                job.analyse = false;
                job.owns_slot = false;
                run(job, &flag);
            }
        });
}

pub mod blend;
pub(crate) mod filed;
mod folder;
mod lazy;
mod shared;
pub mod steady;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
