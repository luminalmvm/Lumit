use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use lumit_core::model::Fingerprint;
use lumit_core::stabilise::analysis::{self, Named};
use lumit_track::solve::SolveError;
use lumit_track::stabilise::pieces::{self, Piece};
use lumit_track::stabilise::{Shape, StabiliseError};
use lumit_track::{FramePlane, Tracker};
use uuid::Uuid;

use super::frames::{self, Opened};
use super::{file_name, frames_in, report, shrunk, tracker_settings, Job, Key};
use crate::track::{AnalysisError, AnalysisKey, AnalysisSettings, MaskTrack, Progress};

const VERSION: u16 = 1;
const PIECE_MAGIC: &[u8; 7] = b"LUMSTP\0";
const CLIP_MAGIC: &[u8; 7] = b"LUMSTC\0";

const HELD_PIECES: usize = 256;

pub(super) fn family(
    fingerprint: &Fingerprint,
    settings: AnalysisSettings,
    masks: &MaskTrack,
    rate: Option<f64>,
    rate_scale: f64,
) -> Key {
    let mut h = blake3::Hasher::new();
    h.update(b"lumit-stabilise-pieces/");
    h.update(&VERSION.to_le_bytes());
    h.update(
        AnalysisKey::new(fingerprint, settings, masks)
            .file_name()
            .as_bytes(),
    );
    h.update(&rate_scale.to_le_bytes());
    if masks.animated() {
        h.update(&rate.unwrap_or(0.0).to_le_bytes());
    }
    *h.finalize().as_bytes()
}

fn salted(family: &Key, with: &[&[u8]]) -> Key {
    let mut h = blake3::Hasher::new();
    h.update(family);
    with.iter().for_each(|w| {
        h.update(w);
    });
    *h.finalize().as_bytes()
}

struct Shelf {
    opened: Opened,
    pieces: Vec<(usize, Arc<Piece>)>,
    users: Vec<Uuid>,
}

fn shelves() -> MutexGuard<'static, HashMap<Key, Shelf>> {
    static SHELVES: OnceLock<Mutex<HashMap<Key, Shelf>>> = OnceLock::new();
    SHELVES
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(super) fn retain(keep: impl Fn(&Uuid) -> bool) {
    shelves().retain(|_, shelf| {
        shelf.users.retain(&keep);
        !shelf.users.is_empty()
    });
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Kept<T> {
    key: Key,
    held: T,
}

#[derive(Clone)]
struct Store {
    family: Key,
    effect: Uuid,
    dir: Option<PathBuf>,
}

impl Store {
    fn of(job: &Job) -> Self {
        Store {
            family: job.family,
            effect: job.effect,
            dir: job.on_disk.then(crate::track::cache_dir).flatten(),
        }
    }

    fn read<T: serde::de::DeserializeOwned>(&self, key: Key, magic: &[u8; 7]) -> Option<T> {
        let bytes = std::fs::read(self.dir.as_ref()?.join(file_name(&key))).ok()?;
        let body = crate::sidecar::unframe(&bytes, magic, VERSION)?;
        let kept: Kept<T> = bincode::deserialize(body).ok()?;
        (kept.key == key).then_some(kept.held)
    }

    fn write<T: serde::Serialize>(&self, key: Key, magic: &[u8; 7], held: T) {
        let Some(dir) = &self.dir else {
            return;
        };
        if let Ok(body) = bincode::serialize(&Kept { key, held }) {
            crate::sidecar::write(
                dir,
                &file_name(&key),
                &crate::sidecar::frame(magic, VERSION, &body),
            );
        }
    }

    fn clip_key(&self) -> Key {
        salted(&self.family, &[b"clip"])
    }

    fn piece_key(&self, piece: usize) -> Key {
        salted(&self.family, &[b"piece", &(piece as u64).to_le_bytes()])
    }

    fn opened(&self) -> Option<Opened> {
        if self.dir.is_some() {
            return self.read(self.clip_key(), CLIP_MAGIC);
        }
        let mut shelves = shelves();
        let shelf = shelves.get_mut(&self.family)?;
        if !shelf.users.contains(&self.effect) {
            shelf.users.push(self.effect);
        }
        Some(shelf.opened)
    }

    fn piece(&self, piece: usize) -> Option<Arc<Piece>> {
        if self.dir.is_some() {
            let found: Piece = self.read(self.piece_key(piece), PIECE_MAGIC)?;
            return found.is_sound().then(|| Arc::new(found));
        }
        let shelves = shelves();
        let shelf = shelves.get(&self.family)?;
        (shelf.pieces.iter())
            .find(|(n, _)| *n == piece)
            .map(|(_, p)| Arc::clone(p))
    }

    fn keep_opened(&self, opened: &Opened) {
        if self.dir.is_some() {
            return self.write(self.clip_key(), CLIP_MAGIC, opened);
        }
        let mut shelves = shelves();
        let shelf = shelves.entry(self.family).or_insert_with(|| Shelf {
            opened: *opened,
            pieces: Vec::new(),
            users: vec![self.effect],
        });
        if shelf.opened != *opened {
            shelf.opened = *opened;
            shelf.pieces.clear();
        }
    }

    fn keep(&self, piece: usize, found: &Arc<Piece>) {
        if self.dir.is_some() {
            return self.write(self.piece_key(piece), PIECE_MAGIC, found.as_ref());
        }
        if let Some(shelf) = shelves().get_mut(&self.family) {
            shelf.pieces.retain(|(n, _)| *n != piece);
            shelf.pieces.push((piece, Arc::clone(found)));
            if shelf.pieces.len() > HELD_PIECES {
                shelf.pieces.remove(0);
            }
        }
    }
}

fn wanted(span: (f64, f64), rate: Option<f64>, o: &Opened) -> (usize, usize) {
    let (from, to) = frames_in(Some(span), rate.unwrap_or(o.fps), o.clip);
    let (from, to) = (from.min(to), from.max(to) + 1);
    pieces::covering((from, to.min(o.clip.saturating_sub(1))), o.clip)
}

fn decoded(piece: usize, clip: usize) -> (usize, usize) {
    let (first, last) = pieces::frames_of(piece, clip);
    (first.saturating_sub(pieces::LEAD), last)
}

fn ranges(todo: &[usize], clip: usize) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for &piece in todo {
        let (first, last) = decoded(piece, clip);
        match out.last_mut() {
            Some(before) if first <= before.1 => before.1 = last,
            _ => out.push((first, last)),
        }
    }
    out
}

fn shape_of(o: &Opened, rate_scale: f64, decoded_from: usize, asked: usize) -> Shape {
    Shape {
        fps: o.fps,
        rate_scale,
        decoded_from: decoded_from as i64,
        first: 0,
        asked: u32::try_from(asked).unwrap_or(u32::MAX),
        width: (o.width as f64 * o.to_layer).round() as u32,
        height: (o.height as f64 * o.to_layer).round() as u32,
        scale: o.to_layer * o.div as f64,
    }
}

fn failed(why: StabiliseError) -> AnalysisError {
    match why {
        StabiliseError::Cancelled => AnalysisError::Cancelled,
        StabiliseError::TooShort => AnalysisError::Solve(SolveError::NoTracks),
    }
}

pub(super) fn run(job: Job, span: (f64, f64), cancel: &Arc<AtomicBool>) -> Progress {
    let (effect, key, source) = (job.effect, job.key, job.source);
    match grown(job, span, cancel, &|step| report(effect, step)) {
        Ok(found) => {
            if !(found.held && analysis::same_again(effect, key, source, found.name)) {
                match found.join(cancel) {
                    Ok((analysis, joined)) => {
                        let named = Named {
                            points: found.points,
                            name: found.name,
                            joined,
                            clip: found.clip,
                        };
                        analysis::file(effect, key, source, named, analysis);
                    }
                    Err(AnalysisError::Cancelled) => return Progress::Cancelled,
                    Err(e) => return Progress::Failed(e),
                }
            }
            Progress::Done
        }
        Err(AnalysisError::Cancelled) => Progress::Cancelled,
        Err(e) => Progress::Failed(e),
    }
}

pub(super) struct Grown {
    pieces: Vec<Arc<Piece>>,
    shape: Shape,
    held: bool,
    clip: usize,
    name: Key,
    points: Key,
}

impl Grown {
    pub(super) fn join(&self, cancel: &Arc<AtomicBool>) -> Result<pieces::Joined, AnalysisError> {
        let pieces: Vec<&Piece> = self.pieces.iter().map(Arc::as_ref).collect();
        let stop = || cancel.load(Ordering::Relaxed);
        pieces::join(&pieces, &self.shape, &stop).map_err(failed)
    }
}

pub(super) fn grown(
    job: Job,
    span: (f64, f64),
    cancel: &Arc<AtomicBool>,
    report: &dyn Fn(Progress),
) -> Result<Grown, AnalysisError> {
    let store = Store::of(&job);
    let (rate, rate_scale, fresh) = (job.rate, job.rate_scale, job.fresh);
    let mut found: HashMap<usize, Arc<Piece>> = HashMap::new();
    let mut opened = store.opened().filter(|_| !fresh);
    if let Some(o) = &opened {
        let (first, last) = wanted(span, rate, o);
        for piece in first..=last {
            if let Some(p) = store.piece(piece) {
                found.insert(piece, p);
            }
        }
        if found.len() <= last - first {
            opened = None;
        }
    }
    let held = opened.is_some();
    let o = match opened {
        Some(o) => o,
        None => follow(job, &store, span, &mut found, cancel, report)?,
    };
    let (first, last) = wanted(span, rate, &o);
    let pieces: Vec<Arc<Piece>> = (first..=last).map_while(|n| found.remove(&n)).collect();
    if pieces.is_empty() {
        return Err(AnalysisError::NoFrames);
    }
    report(Progress::Solving);
    let asked = pieces::frames_of(last, o.clip).1 - pieces::frames_of(first, o.clip).0 + 1;
    let frames: u64 = pieces.iter().map(|p| u64::from(p.frames)).sum();
    let name = salted(
        &store.family,
        &[
            b"joined",
            &(first as u64).to_le_bytes(),
            &(last as u64).to_le_bytes(),
            &frames.to_le_bytes(),
        ],
    );
    Ok(Grown {
        pieces,
        shape: shape_of(&o, rate_scale, 0, asked),
        held,
        clip: o.clip,
        name,
        points: salted(&store.family, &[b"points"]),
    })
}

struct Following {
    piece: usize,
    first: usize,
    from: usize,
    last: usize,
    to: usize,
    tracker: Tracker,
    changes: Vec<f32>,
}

fn follow(
    job: Job,
    store: &Store,
    span: (f64, f64),
    found: &mut HashMap<usize, Arc<Piece>>,
    cancel: &Arc<AtomicBool>,
    report: &dyn Fn(Progress),
) -> Result<Opened, AnalysisError> {
    let (rate, rate_scale) = (job.rate, job.rate_scale);
    let have: Vec<usize> = found.keys().copied().collect();
    let feed = frames::start(
        job.open,
        move |o| {
            let (first, last) = wanted(span, rate, o);
            let todo: Vec<usize> = (first..=last).filter(|n| !have.contains(n)).collect();
            ranges(&todo, o.clip)
        },
        Arc::clone(cancel),
    )
    .ok_or(AnalysisError::Unreadable)?;
    let o = feed.opened;
    let (tw, th) = o.tracked();
    if tw < 32 || th < 32 {
        return Err(AnalysisError::NoFrames);
    }
    store.keep_opened(&o);
    let stop = || cancel.load(Ordering::Relaxed);
    let scale = o.to_layer * o.div as f64;
    let rate = rate.unwrap_or(o.fps).max(1e-6);
    let animated = job.masks.animated();
    let mut todo = (0..pieces::count(o.clip))
        .filter(|n| {
            let (first, last) = decoded(*n, o.clip);
            (feed.ranges.iter()).any(|r| r.0 <= first && last <= r.1)
        })
        .peekable();
    let total: usize = feed.ranges.iter().map(|r| r.1 - r.0 + 1).sum();
    let mut done = 0usize;
    let mut open: Vec<Following> = Vec::new();
    let mut before: Option<(usize, [f32; 64])> = None;
    report(Progress::Tracking { done, total });
    let measured = |f: Following| {
        pieces::measure(
            &f.tracker.finish(),
            &shape_of(&o, rate_scale, f.from, 0),
            &frames::jumps(&f.changes),
            f.piece,
            (f.first as i64, f.to as i64),
            &stop,
        )
        .map(Arc::new)
    };
    for plane in feed.frames.iter() {
        if stop() {
            return Err(AnalysisError::Cancelled);
        }
        while let Some(piece) = todo.next_if(|&n| decoded(n, o.clip).0 <= plane.n) {
            let mut tracker = Tracker::new(tracker_settings(job.settings.density));
            if !animated {
                tracker.set_masks(shrunk(job.masks.at(0.0), scale));
            }
            let (first, last) = pieces::frames_of(piece, o.clip);
            open.push(Following {
                piece,
                first,
                from: plane.n,
                last,
                to: plane.n,
                tracker,
                changes: Vec::new(),
            });
        }
        let sig = frames::signature(&plane.luma, tw, th);
        let change = before
            .filter(|(n, _)| n + 1 == plane.n)
            .map(|(_, was)| frames::change(&was, &sig));
        before = Some((plane.n, sig));
        for f in &mut open {
            if animated {
                let masks = job.masks.at(plane.n as f64 / rate);
                f.tracker.set_masks(shrunk(masks, scale));
            }
            let luma = FramePlane::new(&plane.luma, tw, th).map_err(AnalysisError::Tracking)?;
            f.tracker
                .push(plane.n as i64, luma, None)
                .map_err(AnalysisError::Tracking)?;
            if let Some(change) = change.filter(|_| plane.n > f.from) {
                f.changes.push(change);
            }
            f.to = plane.n;
        }
        done += 1;
        if done.is_multiple_of(4) || done == total {
            report(Progress::Tracking { done, total });
        }
        while let Some(at) = open.iter().position(|f| f.to >= f.last) {
            let f = open.remove(at);
            let piece = f.piece;
            let whole = measured(f).map_err(failed)?;
            store.keep(piece, &whole);
            found.insert(piece, whole);
        }
    }
    if stop() {
        return Err(AnalysisError::Cancelled);
    }
    for f in open {
        let piece = f.piece;
        match measured(f) {
            Ok(part) => {
                found.insert(piece, part);
            }
            Err(StabiliseError::Cancelled) => return Err(AnalysisError::Cancelled),
            Err(StabiliseError::TooShort) => {}
        }
    }
    Ok(o)
}
