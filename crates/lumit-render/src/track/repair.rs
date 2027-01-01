use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use lumit_core::fx::effects::camera_track::{self, repaired, Removed, REMOVED_UNIT};
use lumit_core::model::{Document, Layer, ProjectItem};
use lumit_track::kept::Packed;
use lumit_track::solve::{CameraSolve, SolvedPose};
use lumit_track::TrackSet;
use uuid::Uuid;

use super::solve::Found;
use super::{
    cache_dir, frames, poses, read_sidecar, report, solve, solves, write_sidecar, AnalysisError,
    AnalysisKey, Answer, Job, JobKind, Progress, Solved,
};

const OWN: f64 = 24.0;
const OTHER: f64 = 5.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Repair {
    pub source: Uuid,
    pub whole: Option<AnalysisKey>,
    pub removed: Vec<Removed>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct Kept {
    fps: f64,
    clip_frames: u64,
    scale: f64,
    tracks: Packed,
}

static UNFILED: Mutex<Option<(Uuid, Arc<Kept>)>> = Mutex::new(None);

pub(super) fn forget(keep: impl Fn(&Uuid) -> bool) {
    if let Ok(mut held) = UNFILED.lock() {
        held.take_if(|(id, _)| !keep(id));
    }
}

impl Kept {
    pub(super) fn of(fps: f64, clip_frames: usize, scale: f64, set: &TrackSet) -> Self {
        Kept {
            fps,
            clip_frames: clip_frames as u64,
            scale,
            tracks: Packed::of(set),
        }
    }

    pub(super) fn keep(self, source: Uuid, whole: Option<AnalysisKey>) -> Arc<Self> {
        let filed = whole.zip(cache_dir());
        if let Some((key, dir)) = filed {
            if let Some(bytes) = pack(&self) {
                let span = usize::try_from(self.clip_frames).unwrap_or(usize::MAX);
                write_sidecar(&dir, key.tracks(), self.fps, span, &Answer::Tracks(bytes));
            }
            return Arc::new(self);
        }
        let kept = Arc::new(self);
        if let Ok(mut held) = UNFILED.lock() {
            *held = Some((source, Arc::clone(&kept)));
        }
        kept
    }

    fn find(source: Uuid, whole: Option<AnalysisKey>) -> Option<Arc<Self>> {
        let Some(key) = whole else {
            let held = UNFILED.lock().ok()?;
            return held
                .as_ref()
                .filter(|(id, _)| *id == source)
                .map(|h| Arc::clone(&h.1));
        };
        match read_sidecar(&cache_dir()?, key.tracks())? {
            (_, _, Answer::Tracks(bytes)) => unpack(&bytes).map(Arc::new),
            _ => None,
        }
    }
}

const TRACKS_BYTES: usize = 1 << 30;

fn pack(kept: &Kept) -> Option<Vec<u8>> {
    Some(lz4_flex::compress_prepend_size(
        &bincode::serialize(kept).ok()?,
    ))
}

fn unpack(bytes: &[u8]) -> Option<Kept> {
    let announced = u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?);
    if announced as usize > TRACKS_BYTES {
        return None;
    }
    bincode::deserialize(&lz4_flex::decompress_size_prepended(bytes).ok()?).ok()
}

pub(super) fn solved_again(
    job: Job,
    repair: &Repair,
    cancel: &AtomicBool,
    report: &dyn Fn(Progress),
) -> Result<Found, AnalysisError> {
    let focal = job.settings.focal();
    let kept = match Kept::find(repair.source, repair.whole) {
        Some(kept) => kept,
        None => {
            let (fps, clip_frames, set, scale) = frames::track_frames(job, cancel, report)?;
            Kept::of(fps, clip_frames, scale, &set).keep(repair.source, repair.whole)
        }
    };
    report(Progress::Solving);
    let clip_frames = usize::try_from(kept.clip_frames).unwrap_or(usize::MAX);
    let set = kept.tracks.unpack();
    let whole = whole_solve(repair).or_else(|| {
        let found = solve::solve_set(&mut set.clone(), focal, kept.scale, cancel).ok();
        found.map(|(solve, _)| solve)
    });
    let mut set = set;
    let going = going(&set, &repair.removed, kept.scale);
    set.drop_tracks(&going);
    let (mut solve, misfits) = solve::solve_set(&mut set, focal, kept.scale, cancel)?;
    if let Some(whole) = whole {
        lumit_track::align::align(&mut solve, &whole);
    }
    Ok(Found {
        fps: kept.fps,
        clip_frames,
        answer: Answer::Camera(Box::new(solve)),
        misfits,
    })
}

fn whole_solve(repair: &Repair) -> Option<CameraSolve> {
    if let Some(key) = repair.whole {
        return match read_sidecar(&cache_dir()?, key)?.2 {
            Answer::Camera(solve) => Some(*solve),
            _ => None,
        };
    }
    solves::nearest(repair.source, 0).map(|held| held.solve.clone())
}

fn going(set: &TrackSet, removed: &[Removed], scale: f64) -> HashSet<u32> {
    let (w, h) = set.source_size();
    let half = [w as f64 / 2.0, h as f64 / 2.0];
    let find = |r: &Removed| {
        let at = [0, 1].map(|k| half[k] + r.at[k] as f64 * REMOVED_UNIT * scale);
        set.nearest(r.track, r.frame, at, OWN * scale, OTHER * scale)
    };
    removed.iter().filter_map(find).collect()
}

#[must_use]
pub fn removing(source: Uuid, frame: i64, tracks: &[u32]) -> Vec<Removed> {
    let Some(held) = super::solved(source, frame) else {
        return Vec::new();
    };
    let chosen = held
        .solve
        .points
        .iter()
        .filter(|p| tracks.contains(&p.track));
    chosen
        .filter_map(|p| {
            let pose = poses::pose_near(&held.solve, p.frames[0])?;
            let at = super::surface::onto_picture(pose, p.position)?;
            #[allow(clippy::cast_possible_truncation)]
            let at = at.map(|v| (v / REMOVED_UNIT).round() as i64);
            let (track, frame) = (p.track, pose.frame);
            Some(Removed { track, frame, at })
        })
        .collect()
}

fn without(solve: &mut CameraSolve, removed: &[Removed]) {
    let pose_at = |poses: &[SolvedPose], frame| poses.iter().find(|p| p.frame == frame).copied();
    let gone: HashSet<u32> = removed
        .iter()
        .filter_map(|r| {
            let pose = pose_at(&solve.poses, r.frame)?;
            let point = solve.points.iter().find(|p| p.track == r.track)?;
            let at = super::surface::onto_picture(&pose, point.position)?;
            let off = |k: usize| at[k] - r.at[k] as f64 * REMOVED_UNIT;
            (off(0).hypot(off(1)) <= OWN).then_some(r.track)
        })
        .collect();
    solve.points.retain(|p| !gone.contains(&p.track));
}

pub fn stand_in(from: Uuid, to: Uuid, removed: &[Removed]) {
    for held in solves::all(from) {
        let mut solve = held.solve.clone();
        without(&mut solve, removed);
        if let Some(solved) = Solved::new(held.fps, held.clip_frames, solve) {
            solves::put(to, solved.with_misfits(held.misfits.clone()));
        }
    }
}

pub(super) fn filed(dir: &Path, job: &Job) -> Option<Found> {
    let key = job.key?;
    if let Some((fps, clip_frames, answer)) = read_sidecar(dir, key) {
        return Some(Found {
            fps,
            clip_frames,
            answer,
            misfits: misfits(dir, key, job.kind),
        });
    }
    let (repair, whole) = (job.repair.as_ref()?, job.repair.as_ref()?.whole?);
    if job.analyse {
        return None;
    }
    let (fps, clip_frames, answer) = read_sidecar(dir, whole)?;
    let Answer::Camera(mut solve) = answer else {
        return None;
    };
    without(&mut solve, &repair.removed);
    Some(Found {
        fps,
        clip_frames,
        answer: Answer::Camera(solve),
        misfits: misfits(dir, whole, job.kind),
    })
}

fn misfits(dir: &Path, key: AnalysisKey, kind: JobKind) -> Vec<(u32, f32)> {
    if kind != JobKind::Camera {
        return Vec::new();
    }
    match read_sidecar(dir, key.misfits()) {
        Some((_, _, Answer::Misfits(list))) => list,
        _ => Vec::new(),
    }
}

impl Job {
    #[must_use]
    pub fn repaired(mut self, removed: Vec<Removed>) -> Self {
        if removed.is_empty() || self.kind != JobKind::Camera {
            return self;
        }
        let (source, whole) = (self.media, self.key);
        self.media = repaired(source, &removed);
        self.key = whole.map(|key| key.without(&removed));
        self.repair = Some(Repair {
            source,
            whole,
            removed,
        });
        self
    }
}

#[must_use]
pub fn removed_on(layer: &Layer) -> Vec<Removed> {
    super::camera_track_effect(layer).map_or_else(Vec::new, camera_track::removed)
}

#[must_use]
pub fn repaired_ids(doc: &Document) -> Vec<Uuid> {
    let comps = doc.items.iter().filter_map(|item| match item {
        ProjectItem::Composition(comp) => Some(comp),
        _ => None,
    });
    let layers = comps.flat_map(|comp| &comp.layers);
    layers.filter_map(camera_track::solve_id).collect()
}

pub fn request(job: Job) -> super::Requested {
    super::queue::next(job)
}

pub(super) fn run(job: Job, repair: Repair, cancel: &AtomicBool) -> Result<Found, AnalysisError> {
    let media = job.media;
    let found = solved_again(job, &repair, cancel, &|step| report(media, step))?;
    if cancel.load(Ordering::Relaxed) {
        return Err(AnalysisError::Cancelled);
    }
    Ok(found)
}
