use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use lumit_core::fx::effects::bake_points;
use lumit_core::fx::effects::track_points::{self, Analysis, Baked, Followed};
use lumit_core::model::{
    CameraPose, Composition, Document, EffectInstance, EffectValue, Fingerprint, Layer, LayerKind,
};
use lumit_core::track::{
    LinkedPose, PlanarTrackStore, Quad, SolvedRange, CAMERA_TRACK, PLANAR_TRACK,
};
use lumit_track::{
    blobs::BlobSettings, blobs::BlobTracker, exclude::ExclusionMask, geom::Mat3,
    pairs::select_keyframes, pairs::GeometrySettings, planar::point_outlines, planar::points_quad,
    planar::quad_outline, planar::solve_planar_cancellable, planar::solve_points_cancellable,
    planar::PlanarError, planar::PlanarSettings, planar::PlanarTrack, planar::PointSettings,
    segment::detect_zoom, segment::segment_dynamic_tracks, segment::SegmentSettings,
    segment::ZoomSettings, solve::solve_camera_cancellable, solve::CameraSolve, solve::SolveError,
    solve::SolveSettings, solve::SolvedPose, FramePlane, TrackError, TrackSettings, Tracker,
};
use uuid::Uuid;

use crate::sidecar;
mod keys;
mod luma;
mod poses;
use luma::analysis_scale;
mod solve;
#[cfg(test)]
use solve::analyse;
use solve::{bake, is_bake_points, pack_bake};
mod regions;

mod analysis_settings;
mod frames;
mod rescale;
mod shot;
mod solves;
use frames::track_frames;
use rescale::{rescale, rescale_planar};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnalysisSettings {
    pub density: u32,
    pub use_masks: bool,
    pub follow: u32,
    pub focal_bits: u64,
}

impl Default for AnalysisSettings {
    fn default() -> Self {
        AnalysisSettings {
            density: lumit_core::fx::effects::camera_track::DENSITY_DEFAULT,
            use_masks: true,
            follow: lumit_core::fx::effects::planar_track::FOLLOW_DEFAULT,
            focal_bits: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MaskTrack {
    masks: Vec<lumit_core::mask::Mask>,
    to_analysis: f64,
    bounds: Vec<Vec<[f64; 2]>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AnalysisKey([u8; 32]);

pub trait LumaFrames {
    fn info(&self) -> (usize, u32, u32, f64);
    fn luma(&mut self, n: usize) -> Option<Vec<f32>>;
    fn analysis_scale(&self) -> f64 {
        1.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum JobKind {
    Camera,
    Planar { quad: Quad },
    Points { regions: PointRegions },
    TrackPoints(Analysis),
    Bake,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointRegions {
    pub points: [[f64; 2]; 2],
    pub two: bool,
    pub radius: f64,
}

pub struct Job {
    pub media: Uuid,
    pub key: Option<AnalysisKey>,
    pub settings: AnalysisSettings,
    pub kind: JobKind,
    pub masks: MaskTrack,
    pub open: Box<dyn FnOnce() -> Option<Box<dyn LumaFrames>> + Send>,
    pub analyse: bool,
    pub range: Option<(f64, f64)>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Progress {
    Queued,
    Tracking { done: usize, total: usize },
    Solving,
    Done,
    Cancelled,
    Failed(AnalysisError),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AnalysisError {
    #[error("the media could not be read")]
    Unreadable,
    #[error("the media has no frames to track")]
    NoFrames,
    #[error("the frames could not be tracked: {0}")]
    Tracking(TrackError),
    #[error("the shot could not be solved: {0}")]
    Solve(SolveError),
    #[error("the surface could not be followed: {0}")]
    Planar(PlanarError),
    #[error("the analysis was cancelled")]
    Cancelled,
    #[error("there is not enough video memory")]
    TooBig,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Solved {
    pub fps: f64,
    pub clip_frames: usize,
    pub first_frame: i64,
    pub last_frame: i64,
    poses: Vec<CameraPose>,
    pub solve: CameraSolve,
}

const FORMAT_VERSION: u16 = 4;

const MAGIC: &[u8; 7] = b"LUMTRK\0";

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Answer {
    Camera(Box<CameraSolve>),
    Planar(Box<PlanarTrack>),
    Points(Vec<Followed>),
    Bake(Vec<u8>),
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Record {
    key: [u8; 32],
    fps: f64,
    clip_frames: u64,
    answer: Answer,
}

fn encode(key: AnalysisKey, fps: f64, clip_frames: usize, answer: &Answer) -> Option<Vec<u8>> {
    let body = bincode::serialize(&Record {
        key: key.0,
        fps,
        clip_frames: clip_frames as u64,
        answer: answer.clone(),
    })
    .ok()?;
    Some(sidecar::frame(MAGIC, FORMAT_VERSION, &body))
}

pub(crate) fn decode(bytes: &[u8], key: AnalysisKey) -> Option<(f64, usize, Answer)> {
    let body = sidecar::unframe(bytes, MAGIC, FORMAT_VERSION)?;
    let record: Record = bincode::deserialize(body).ok()?;
    let clip_frames = usize::try_from(record.clip_frames).unwrap_or(usize::MAX);
    (record.key == key.0).then_some((record.fps, clip_frames, record.answer))
}

fn read_sidecar(dir: &Path, key: AnalysisKey) -> Option<(f64, usize, Answer)> {
    let bytes = std::fs::read(dir.join(key.file_name())).ok()?;
    decode(&bytes, key)
}

fn write_sidecar(dir: &Path, key: AnalysisKey, fps: f64, clip_frames: usize, answer: &Answer) {
    if let Some(bytes) = encode(key, fps, clip_frames, answer) {
        sidecar::write(dir, &key.file_name(), &bytes);
    }
}

pub(crate) fn cache_dir() -> Option<PathBuf> {
    test_cache_dir().or_else(lumit_project::track_cache_dir)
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

#[derive(Debug, Clone, PartialEq)]
pub struct PlanarSolved {
    pub fps: f64,
    pub clip_frames: usize,
    pub track: PlanarTrack,
}

fn planars() -> &'static RwLock<HashMap<Uuid, Arc<PlanarSolved>>> {
    static PLANARS: OnceLock<RwLock<HashMap<Uuid, Arc<PlanarSolved>>>> = OnceLock::new();
    PLANARS.get_or_init(|| RwLock::new(HashMap::new()))
}

struct Jobs {
    running: Option<(Uuid, Arc<AtomicBool>)>,
    progress: HashMap<Uuid, Progress>,
}

fn jobs() -> &'static Mutex<Jobs> {
    static JOBS: OnceLock<Mutex<Jobs>> = OnceLock::new();
    JOBS.get_or_init(|| {
        Mutex::new(Jobs {
            running: None,
            progress: HashMap::new(),
        })
    })
}

pub struct Store;

#[must_use]
pub fn planar(track: Uuid) -> Option<Arc<PlanarSolved>> {
    planars().read().ok()?.get(&track).cloned()
}

pub fn publish_planar(track: Uuid, fps: f64, clip_frames: usize, answer: PlanarTrack) {
    if let Ok(mut held) = planars().write() {
        held.insert(
            track,
            Arc::new(PlanarSolved {
                fps,
                clip_frames,
                track: answer,
            }),
        );
    }
}

#[must_use]
pub fn solved(media: Uuid, frame: i64) -> Option<Arc<Solved>> {
    solves::nearest(media, frame)
}

/// How far `media`'s analysis has got, or `None` if none was ever asked for.
#[must_use]
pub fn progress(media: Uuid) -> Option<Progress> {
    jobs().lock().ok()?.progress.get(&media).cloned()
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProjectedPoint {
    pub track: u32,
    pub x: f64,
    pub y: f64,
    pub depth: f64,
}

/// `media`'s point cloud as it lands on solved frame `frame`.
///
/// The tracker's own projection, `f · p.xy / p.z` with `p = R(P − C)` — the
/// same equation `to_camera_pose` is derived from, so a dot drawn here and
/// the picture drawn through the compositor's matrix agree by construction
/// rather than by a second implementation being kept in step. A point behind
/// the camera has no place on the picture and is simply not returned.
#[must_use]
pub fn projected_points(media: Uuid, frame: i64) -> Vec<ProjectedPoint> {
    let Some(solved) = solved(media, frame) else {
        return Vec::new();
    };
    let Some(pose) = solved
        .solve
        .poses
        .iter()
        .find(|p| p.frame == frame)
        .or_else(|| solved.solve.poses.first())
    else {
        return Vec::new();
    };
    let r = pose.rotation;
    let c = pose.position;
    let mut out: Vec<ProjectedPoint> = Vec::with_capacity(solved.solve.points.len());
    let seen =
        |p: &&lumit_track::solve::ScenePoint| (p.frames[0]..=p.frames[1]).contains(&pose.frame);
    for point in solved.solve.points.iter().filter(seen) {
        let d = [
            point.position[0] - c[0],
            point.position[1] - c[1],
            point.position[2] - c[2],
        ];
        let p = [
            r[0][0] * d[0] + r[0][1] * d[1] + r[0][2] * d[2],
            r[1][0] * d[0] + r[1][1] * d[1] + r[1][2] * d[2],
            r[2][0] * d[0] + r[2][1] * d[1] + r[2][2] * d[2],
        ];
        if p[2] <= 1e-6 || !p[2].is_finite() {
            continue;
        }
        out.push(ProjectedPoint {
            track: point.track,
            x: pose.focal_px * p[0] / p[2],
            y: pose.focal_px * p[1] / p[2],
            depth: p[2],
        });
    }
    let near = out.iter().map(|p| p.depth).fold(f64::INFINITY, f64::min);
    let far = out
        .iter()
        .map(|p| p.depth)
        .fold(f64::NEG_INFINITY, f64::max);
    let spread = far - near;
    for p in &mut out {
        p.depth = if spread > 1e-9 {
            ((far - p.depth) / spread).clamp(0.0, 1.0)
        } else {
            1.0
        };
    }
    out
}

/// Where the named tracks sit in the world, averaged — the position the
/// creation gesture puts a Null or a Solid at.
///
/// The tracker's world **is** Lumit's comp-pixel world: `to_camera_pose` hands
/// a camera centre straight over as a `position`, so a scene point needs no
/// conversion either. `None` when none of the ids names a solved point.
#[must_use]
pub fn point_centroid(media: Uuid, frame: i64, tracks: &[u32]) -> Option<[f64; 3]> {
    let solved = solved(media, frame)?;
    let mut sum = [0.0f64; 3];
    let mut n = 0u32;
    for point in &solved.solve.points {
        if !tracks.contains(&point.track) {
            continue;
        }
        for (s, v) in sum.iter_mut().zip(point.position) {
            *s += v;
        }
        n += 1;
    }
    (n > 0).then(|| sum.map(|s| s / f64::from(n)))
}

/// The renderer's solves with `doc`, for the parent walk: a solved camera among
/// a layer's parents is placed by its solve.
#[must_use]
pub fn solves_for(doc: &Arc<Document>) -> lumit_core::model::Solves<'_> {
    Some((doc, &Store))
}

/// The **active** camera's placement at comp time `t`, with its solve link
/// and its parents followed. The reading the render path takes, replacing
/// [`lumit_core::model::Composition::camera_pose`], which answers only what the
/// document holds. With no camera layer it is the default camera After
/// Effects draws 3D layers through.
#[must_use]
pub fn camera_pose(doc: &Arc<Document>, comp: &Composition, t: f64) -> CameraPose {
    lumit_core::track::active_camera_pose(doc, comp, t).unwrap_or_else(|| {
        lumit_core::camera::default_pose(f64::from(comp.width), f64::from(comp.height))
    })
}

#[must_use]
pub fn linked_pose(doc: &Arc<Document>, comp: &Composition, t: f64) -> Option<LinkedPose> {
    lumit_core::track::camera_pose_at(doc, comp, t, &Store)
}

/// Forget every solve and every progress reading — what closing a project does.
/// The sidecar is untouched, so reopening reads them straight back.
pub fn clear() {
    solves::retain(|_| false);
    if let Ok(mut held) = planars().write() {
        held.clear();
    }
    track_points::retain(|_| false);
    bake_points::retain(|_| false);
    if let Ok(mut held) = jobs().lock() {
        held.progress.clear();
    }
}

/// Forget the solves and progress readings stored under `ids`, and no others.
/// What closing a project does with its own media and Planar track instances
/// (see [`owned_ids`]), since the store is shared by every project in the
/// process and another one's solves are not this one's to drop. The sidecar is
/// untouched, so reopening reads them straight back.
pub fn forget(ids: &[Uuid]) {
    let ids: std::collections::HashSet<_> = ids.iter().copied().collect();
    solves::retain(|id| !ids.contains(id));
    if let Ok(mut held) = planars().write() {
        held.retain(|id, _| !ids.contains(id));
    }
    track_points::retain(|id| !ids.contains(id));
    bake_points::retain(|id| !ids.contains(id));
    if let Ok(mut held) = jobs().lock() {
        held.progress.retain(|id, _| !ids.contains(id));
    }
}

/// Every id a document's solves are stored under: its footage items, which key
/// the camera solves and the progress readings, and its Planar track instances,
/// enabled or not, which key the planar ones.
#[must_use]
pub fn owned_ids(doc: &Document) -> Vec<Uuid> {
    let mut ids = Vec::new();
    for item in &doc.items {
        match item {
            lumit_core::model::ProjectItem::Footage(f) => ids.push(f.id),
            lumit_core::model::ProjectItem::Composition(comp) => ids.extend(
                comp.effects()
                    .filter(|e| {
                        e.effect.match_name == PLANAR_TRACK
                            || e.effect.match_name == track_points::MATCH_NAME
                            || e.effect.match_name == bake_points::MATCH_NAME
                    })
                    .map(|e| e.id),
            ),
            _ => {}
        }
    }
    ids
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Requested {
    Started,
    Busy,
    Refused,
}

/// Start `job` on its own thread.
///
/// Returns as soon as the thread is spawned; the cache probe happens *there*, so
/// no caller — least of all the interface thread — ever waits on the disk
/// (docs/14 §1.1).
pub fn request(job: Job) -> Requested {
    start(job.media, move |cancel| run(job, cancel))
}

/// Claim the one analysis slot for `media` and run `work` on a thread of its
/// own, handed the flag Cancel raises.
pub(crate) fn start(media: Uuid, work: impl FnOnce(&AtomicBool) + Send + 'static) -> Requested {
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let Ok(mut held) = jobs().lock() else {
            return Requested::Refused;
        };
        if held.running.is_some() {
            return Requested::Busy;
        }
        held.running = Some((media, Arc::clone(&cancel)));
        held.progress.insert(media, Progress::Queued);
    }
    let spawned = std::thread::Builder::new()
        .name("lumit-track".into())
        .spawn(move || work(&cancel));
    if spawned.is_err() {
        // The slot was claimed above and nothing will ever release it, so it is
        // released here — otherwise one failed spawn would answer `Busy` for the
        // rest of the session.
        finish(media, None);
        return Requested::Refused;
    }
    Requested::Started
}

/// Every cached solve a document could be holding, as warm-pass jobs: one for
/// each footage item a layer wears an enabled Camera track on.
///
/// Read off the document straight after its media is relinked, which is when
/// `absolute_path` and the fingerprint are both filled in — no file is opened
/// here and none is opened by the jobs, which carry `analyse: false` and
/// therefore never get past the sidecar probe.
///
/// One job for each stretch of a **media**, not per layer: of two layers showing
/// the same frames the store can hold one answer, and the first in document
/// order wins. Two shots of one file are two answers.
///
/// A footage item with no fingerprint or no resolved path is skipped: it is
/// offline, and there is nothing to name a solve with.
#[must_use]
pub fn warm_jobs(doc: &Document) -> Vec<Job> {
    let mut seen: Vec<(Uuid, f64, f64)> = Vec::new();
    let mut out = Vec::new();
    for item in &doc.items {
        let lumit_core::model::ProjectItem::Composition(comp) = item else {
            continue;
        };
        for layer in &comp.layers {
            // A bake is filed under its instance and may sit on any kind of
            // layer, so it is read back before the footage test below.
            let bakes = layer.effects.iter().filter(is_bake_points);
            out.extend(bakes.map(|fx| Job {
                media: fx.id,
                key: Some(AnalysisKey::bake(fx.id)),
                settings: AnalysisSettings::default(),
                kind: JobKind::Bake,
                masks: MaskTrack::default(),
                open: Box::new(|| None),
                analyse: false,
                range: None,
            }));
            shot::warm(doc, comp, layer, &mut seen, &mut out);
        }
    }
    out
}

/// Read every one of `jobs` back out of the sidecar, on one thread, filling the
/// store with whatever is already there. What opening a project does:
/// until this runs, a solve-linked camera resolves only after somebody presses
/// Analyse in the session, though the answer was on the disk all along.
///
/// **Not [`request`], deliberately.** `request` owns the one-analysis-at-a-time
/// slot, so warming the second tracked clip of a project would answer
/// [`Requested::Busy`] and simply not happen. A warm pass is a small file read
/// per clip and nothing else — no decoder, no minutes — so the whole batch runs
/// on one thread of its own, claims no slot, and cannot collide with an analysis
/// the user starts while it is going.
///
/// `analyse` is forced off on the way past: nothing this function is handed may
/// start tracking a clip nobody asked about.
pub fn warm(jobs: Vec<Job>) {
    if jobs.is_empty() {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("lumit-track-warm".into())
        .spawn(move || {
            let never = AtomicBool::new(false);
            for mut job in jobs {
                job.analyse = false;
                run(job, &never);
            }
        });
}

/// Stop `media`'s analysis. Running: the flag is raised and the run ends between
/// frames or inside the solve. Not running: the reading is set to cancelled, so
/// a job still waiting to start does not.
pub fn cancel(media: Uuid) {
    let Ok(mut held) = jobs().lock() else {
        return;
    };
    if let Some((running, flag)) = &held.running {
        if *running == media {
            flag.store(true, Ordering::Relaxed);
        }
    }
    held.progress.insert(media, Progress::Cancelled);
}

pub(crate) fn report(media: Uuid, step: Progress) {
    if let Ok(mut held) = jobs().lock() {
        held.progress.insert(media, step);
    }
}

/// Take the job off the running slot and publish its outcome.
///
/// `None` **forgets** the media instead: a warm pass that found nothing, or a
/// spawn that never happened, has nothing to say about it, and leaving `Queued`
/// standing would have the interface waiting on a job that will never run.
pub(crate) fn finish(media: Uuid, outcome: Option<Progress>) {
    if let Ok(mut held) = jobs().lock() {
        if held.running.as_ref().is_some_and(|(m, _)| *m == media) {
            held.running = None;
        }
        match outcome {
            Some(step) => held.progress.insert(media, step),
            None => held.progress.remove(&media),
        };
    }
}

pub(crate) fn run(job: Job, cancel: &AtomicBool) {
    solve::run(job, cancel);
}

/// `clip_frames` is the **clip's** own length, or the span the Frames row
/// asked for, which is what makes the solve
/// able to say whether it covers all of it ([`Solved::is_partial`]); it is not
/// derivable from the poses, which describe only the span that was solved.
///
/// Public because this is how a solve gets in and there is exactly one way: an
/// analysis finishing, a sidecar being read back — and the bridge's own tests,
/// which need a solve in the store without an encoder to make one out of.
pub fn publish(media: Uuid, fps: f64, clip_frames: usize, solve: CameraSolve) {
    if let Some(solved) = Solved::new(fps, clip_frames, solve) {
        solves::put(media, solved);
    }
}

/// Start baking the stream wired into the Bake points instance `effect`, on
/// `layer` of `comp`, over the layer's whole span.
///
/// It shares the one slot, the progress readings and Cancel with the
/// analyses, filed under the instance as a Planar track is. A bake is not a
/// [`Job`] because it reads the document and not a file's frames. Pressing
/// Bake always bakes: the file from last time is replaced, never read back,
/// since what it was made from may have changed in a way the fingerprint
/// cannot see.
pub fn request_bake(doc: Arc<Document>, comp: Uuid, layer: Uuid, effect: Uuid) -> Requested {
    start(effect, move |cancel| {
        let step = |step| report(effect, step);
        let outcome = match bake(&doc, comp, layer, effect, cancel, &step) {
            Ok(baked) => {
                // Written before the table is filled, as a solve is.
                if let (Some(dir), Some(bytes)) = (cache_dir(), pack_bake(&baked)) {
                    let (key, span) = (AnalysisKey::bake(effect), baked.span as usize);
                    write_sidecar(&dir, key, baked.fps, span, &Answer::Bake(bytes));
                }
                bake_points::publish(effect, baked);
                Progress::Done
            }
            Err(AnalysisError::Cancelled) => Progress::Cancelled,
            Err(e) => Progress::Failed(e),
        };
        finish(effect, Some(outcome));
    })
}

/// How many tracks must carry across a frame boundary for anything past it to
/// be solvable at all.
///
/// **The solver's own minimum, not a taste.** Every later phase stands on
/// two-view geometry between frames, and its minimal sample is seven
/// correspondences (the 7-point fundamental); eight is the smallest set that
/// can be *verified* rather than merely fitted, since a fit through exactly its
/// minimal sample has nothing left over to disagree with it. Below that the
/// chain of correspondence is **severed** at that frame: no geometry through it
/// can be estimated, so no frame after it can be tied to any frame before it,
/// however well the frames after it track among themselves. That is a
/// statement about the arithmetic rather than a threshold anyone tuned, which
/// is why it is the signal the job stops on.
///
/// ponytail: a hard geometric floor and nothing else. A shot that degrades
/// badly without ever crossing it still solves badly, and says so through the
/// mean reprojection error the status row already reports; a relative-collapse
/// detector (carriage falling to a fraction of its own recent level) is the
/// upgrade if real footage turns out to need one, and it would need a threshold
/// somebody has to defend.
const MIN_CARRIED: usize = 8;

/// The frames, first and last, of a `clip`-frame source at `fps` that a job's
/// `range` of source seconds covers, picked as a layer picks the frame it
/// shows. All of them without one.
fn frames_in(range: Option<(f64, f64)>, fps: f64, clip: usize) -> (usize, usize) {
    let pick = |t| lumit_core::pixels::frame_pick(t, fps, clip, false, None).0;
    range.map_or((0, clip - 1), |(a, b)| (pick(a), pick(b)))
}

#[must_use]
pub fn camera_track_effect(layer: &Layer) -> Option<&EffectInstance> {
    layer
        .effects
        .iter()
        .find(|e| e.enabled && e.effect.match_name == CAMERA_TRACK)
}

/// Build the job for the tracked layer `layer` of `comp`, ready to hand to
/// [`request`]. `path` is where the frontend resolved the media to (the
/// document keeps no absolute paths, so only the frontend can say).
///
/// `None` when the layer is not footage, or carries no enabled Camera track.
#[must_use]
pub fn job_for(
    layer: &Layer,
    path: impl Into<lumit_media::sequence::MediaSource>,
    fingerprint: &Fingerprint,
    analyse: bool,
) -> Option<Job> {
    let path: lumit_media::sequence::MediaSource = path.into();
    let LayerKind::Footage { item } = layer.kind else {
        return None;
    };
    let settings = AnalysisSettings::of(camera_track_effect(layer)?);
    let masks = MaskTrack::of(layer, settings, 1.0);
    Some(Job {
        media: item,
        key: Some(AnalysisKey::new(fingerprint, settings, &masks)),
        settings,
        kind: JobKind::Camera,
        masks,
        open: Box::new(move || MediaLuma::open(&path).map(|s| Box::new(s) as Box<dyn LumaFrames>)),
        analyse,
        range: None,
    })
}

/// The Planar track instance on `layer`, if it carries an enabled one — the
/// first in stack order, so the answer never depends on the playhead.
#[must_use]
pub fn planar_track_effect(layer: &Layer) -> Option<&EffectInstance> {
    layer
        .effects
        .iter()
        .find(|e| e.enabled && e.effect.match_name == PLANAR_TRACK)
}

/// The reference quad an instance declares, in [`Quad`] order.
///
/// The eight rows are px@comp, and for a footage layer those *are* the
/// source raster the tracker works in (§5b's seventh deviation), so nothing
/// converts. A row the instance does not carry reads as the effect's own
/// default rather than failing (docs/14 §4) — but a *static* read is the only
/// honest one here: the quad is the shape the surface has on the reference
/// frame, and animating it would be asking the tracker to follow a moving
/// target from a moving start.
#[must_use]
pub fn planar_quad(fx: &EffectInstance) -> Quad {
    let at = |id: &str| match fx.param(id) {
        Some(EffectValue::Float(p)) => p.value_at(0.0),
        _ => 0.0,
    };
    [
        [at("upper_left_x"), at("upper_left_y")],
        [at("upper_right_x"), at("upper_right_y")],
        [at("lower_left_x"), at("lower_left_y")],
        [at("lower_right_x"), at("lower_right_y")],
    ]
}

/// The point rows off a Planar track instance, read statically at layer time
/// zero exactly as the quad is and for the same reason: they are where the
/// things being followed are on the reference frame.
#[must_use]
pub fn planar_points(fx: &EffectInstance, follow: u32) -> PointRegions {
    let at = |id: &str, fallback: f64| match fx.param(id) {
        Some(EffectValue::Float(p)) => p.value_at(0.0),
        _ => fallback,
    };
    PointRegions {
        points: [
            [at("point1_x", 0.0), at("point1_y", 0.0)],
            [at("point2_x", 0.0), at("point2_y", 0.0)],
        ],
        two: follow == lumit_core::fx::effects::planar_track::FOLLOW_TWO_POINTS,
        // A region of nothing would exclude the whole frame and refuse; the
        // schema's own default is the answer to a row that is not there.
        radius: (at("region", 80.0) * 0.5).max(1.0),
    }
}

/// Build the job for a layer wearing a Planar track.
///
/// Filed under the **effect instance**, not the media: what was tracked is the
/// quad, and two Planar tracks on one clip are two answers. The sidecar key
/// still carries the file's fingerprint — the answer depends on the pixels as
/// much as on the quad — so a second project opening the same rushes with the
/// same quad finds the same file.
///
/// `None` when the layer is not footage, or carries no enabled Planar track.
#[must_use]
pub fn planar_job_for(
    layer: &Layer,
    path: impl Into<lumit_media::sequence::MediaSource>,
    fingerprint: &Fingerprint,
    analyse: bool,
) -> Option<Job> {
    let path: lumit_media::sequence::MediaSource = path.into();
    let LayerKind::Footage { .. } = layer.kind else {
        return None;
    };
    let mut job = planar_job(
        layer,
        Box::new(move || MediaLuma::open(&path).map(|s| Box::new(s) as Box<dyn LumaFrames>)),
        analyse,
    )?;
    job.key = Some(AnalysisKey::new(fingerprint, job.settings, &job.masks));
    Some(job)
}

/// [`planar_job_for`] for a **Precomp** layer: the nested comp is what is
/// followed, and its frames are rendered rather than decoded.
///
/// At the comp's own size, so the quad and the answer are both in the layer's
/// own pixels and nothing converts. No sidecar entry, for the Camera track's
/// reason ([`Job::key`]): the answer lives for as long as the project is open.
///
/// `None` when the layer is not a precomp, or carries no enabled Planar track.
#[must_use]
pub fn planar_job_for_precomp(doc: &Arc<Document>, layer: &Layer, analyse: bool) -> Option<Job> {
    let LayerKind::Precomp { comp: nested } = layer.kind else {
        return None;
    };
    planar_job(layer, comp_frames(doc, nested), analyse)
}

fn comp_frames(doc: &Arc<Document>, nested: Uuid) -> OpenFrames {
    let doc = Arc::clone(doc);
    Box::new(move || {
        CompLuma::open_at(doc, nested, 1.0).map(|s| Box::new(s) as Box<dyn LumaFrames>)
    })
}

type OpenFrames = Box<dyn FnOnce() -> Option<Box<dyn LumaFrames>> + Send>;

fn planar_job(layer: &Layer, open: OpenFrames, analyse: bool) -> Option<Job> {
    let fx = planar_track_effect(layer)?;
    let settings = AnalysisSettings::of(fx);
    let (kind, masks) = if settings.points() {
        let regions = planar_points(fx, settings.follow);
        (
            JobKind::Points { regions },
            MaskTrack::of(layer, settings, 1.0).within_all(regions.outlines()),
        )
    } else {
        let quad = planar_quad(fx);
        (
            JobKind::Planar { quad },
            MaskTrack::of(layer, settings, 1.0).within(quad_outline(quad)),
        )
    };
    Some(Job {
        media: fx.id,
        key: None,
        settings,
        kind,
        masks,
        open,
        analyse,
        range: None,
    })
}

pub fn track_points_effects(layer: &Layer) -> impl Iterator<Item = &EffectInstance> {
    layer
        .effects
        .iter()
        .filter(|e| e.enabled && e.effect.match_name == track_points::MATCH_NAME)
}

/// Build the job for the Track points instance `fx` on `layer`.
///
/// Filed under the effect instance, as a Planar track is and for its reason:
/// two of them on one clip, one following features and one blobs, are two
/// answers. The layer's masks are not read.
///
/// `None` when the layer is not footage.
#[must_use]
pub fn points_job_for(
    layer: &Layer,
    fx: &EffectInstance,
    path: impl Into<lumit_media::sequence::MediaSource>,
    fingerprint: &Fingerprint,
    analyse: bool,
) -> Option<Job> {
    let path: lumit_media::sequence::MediaSource = path.into();
    let analysis = Analysis::of(fx, layer)?;
    Some(Job {
        media: fx.id,
        key: Some(AnalysisKey::points(fingerprint, &analysis)),
        settings: AnalysisSettings::default(),
        kind: JobKind::TrackPoints(analysis),
        masks: MaskTrack::default(),
        open: Box::new(move || MediaLuma::open(&path).map(|s| Box::new(s) as Box<dyn LumaFrames>)),
        analyse,
        range: None,
    })
}

/// [`points_job_for`] for a **Precomp** layer, on [`planar_job_for_precomp`]'s
/// terms: the nested comp rendered at its own size, and no sidecar entry.
///
/// `None` when the layer is not a precomp.
#[must_use]
pub fn points_job_for_precomp(
    doc: &Arc<Document>,
    layer: &Layer,
    fx: &EffectInstance,
    analyse: bool,
) -> Option<Job> {
    let LayerKind::Precomp { comp: nested } = layer.kind else {
        return None;
    };
    Some(Job {
        media: fx.id,
        key: None,
        settings: AnalysisSettings::default(),
        kind: JobKind::TrackPoints(Analysis::of(fx, layer)?),
        masks: MaskTrack::default(),
        open: comp_frames(doc, nested),
        analyse,
        range: None,
    })
}

/// Build the job for a **Precomp** layer wearing a Camera track: the
/// nested composition is the tracked source, and its frames are rendered rather
/// than decoded.
///
/// `None` when the layer is not a precomp, names a comp that is gone, or carries
/// no enabled Camera track. `analyse` is ignored to the extent that a nested
/// comp has no sidecar entry to warm — see [`Job::key`] — so a job built here
/// with `analyse: false` does nothing at all, honestly.
#[must_use]
pub fn job_for_precomp(doc: &Arc<Document>, layer: &Layer, analyse: bool) -> Option<Job> {
    let LayerKind::Precomp { comp: nested } = layer.kind else {
        return None;
    };
    let settings = AnalysisSettings::of(camera_track_effect(layer)?);
    let scale = analysis_scale(doc.comp(nested)?);
    let doc = Arc::clone(doc);
    Some(Job {
        media: nested,
        key: None,
        settings,
        kind: JobKind::Camera,
        // The masks are in the precomp layer's own pixels, which are the nested
        // comp's raster — so they need the render scale, the one case where the
        // factor is not one.
        masks: MaskTrack::of(layer, settings, scale),
        open: Box::new(move || {
            CompLuma::open(doc, nested).map(|s| Box::new(s) as Box<dyn LumaFrames>)
        }),
        analyse,
        range: None,
    })
}

/// [`LumaFrames`] over a media file, through the same frame index and decoder
/// every other consumer opens (docs/impl/media-io.md §2).
pub struct MediaLuma {
    decoder: lumit_media::decode::VideoDecoder,
    frames: usize,
    width: u32,
    height: u32,
    fps: f64,
}

/// [`LumaFrames`] over a **nested composition**, rendered frame by frame through
/// the same headless walk an export uses (preview and export are one
/// walk, so an analysis sees exactly the picture the comp makes).
///
/// Its own renderer on its own device, like an export's, so an analysis never
/// contends with the Viewer's GPU work; and built inside [`Job::open`], so the
/// device is created on the analysis thread rather than the caller's.
pub struct CompLuma {
    renderer: crate::headless::HeadlessRenderer,
    doc: Arc<Document>,
    comp: Uuid,
    frames: usize,
    /// The analysis raster — the comp's own size reduced by [`Self::scale`].
    width: u32,
    height: u32,
    fps: f64,
    scale: f32,
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
