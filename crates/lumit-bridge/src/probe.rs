//! The footage probe worker and the session's probe cache.
//!
//! # In plain terms
//!
//! "Probing" a file means opening it far enough to read its vital statistics —
//! how big the picture is, how fast it runs, how long it lasts, whether it
//! carries sound. It is not a decode, but it is still FFmpeg opening a
//! container off a disk, and on a slow drive or a network share it can take
//! long enough to be felt.
//!
//! It was felt, because it happened *while the user waited*: dropping footage
//! into a composition probed the file on the very thread the interface was
//! calling on, so the editor stopped until the answer came back. This module
//! moves that work to a **worker thread** that probes in the background, and
//! keeps what it learns in a small cache the interface reads from.
//!
//! Two entry points, and the difference between them is the whole design:
//!
//! - [`request`] says "this file will be asked about soon" and returns at once.
//!   Importing a file, opening a project and reloading all say it, so the
//!   answers are usually already waiting by the time a panel asks.
//! - [`ensure_probed`] says "I need the answer now". It takes a cached answer
//!   when there is one and otherwise probes on the spot — the **fallback** that
//!   makes this a speed-up and never a change of behaviour. Every route that
//!   used to call `lumit_media::probe::probe` directly calls this instead, so
//!   the answer is identical whether or not the worker got there first.
//!
//! **Nothing is drained and nothing is polled**, and that is deliberate. The
//! worker files its results straight into the cache under a key that carries
//! the file's own size and modification time, so a result can only ever be read
//! back for the exact file it was taken from — the same discipline the
//! decode-ahead threads use (`lumit_render::prefetch`: correctness rides the key, not
//! timing). A file that is replaced, moved or deleted between one question and
//! the next re-stamps to a different key and is probed again, which is what
//! keeps `get_status` as honest as it was when it asked the file every time.
//!
//! The lock is never held across a probe: a look-up takes it, clones what it
//! found and lets go; a miss probes with nothing held and takes the lock back
//! only to file the result (docs/14 §3).

#[cfg(feature = "media")]
use crate::api::footage::FootageReference;
#[cfg(feature = "media")]
use lumit_media::sequence::MediaSource;
#[cfg(feature = "media")]
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{channel, Receiver, Sender},
        Arc, Condvar, Mutex, OnceLock,
    },
    time::SystemTime,
};

/// What a probe found, or that the file was tried and would not read.
///
/// The failure is remembered as well as the success: a file that does not probe
/// is asked about just as often as one that does (every Project panel rebuild
/// asks its status), and re-opening a broken container each time is the same
/// cost with none of the reward. It is remembered against the file's own stamp.
#[cfg(feature = "media")]
#[derive(Clone)]
pub(crate) enum Probed {
    Ready(Arc<lumit_media::probe::MediaProbe>),
    Unreadable,
}

/// A file's identity for cache purposes: its length and modification time.
///
/// Cheap — one `stat` — and enough to notice the cases that matter: a relink to
/// a different file, a re-export over the top of the old one, a file that has
/// gone away. It is not a content hash and does not pretend to be; the cost of
/// being wrong is one stale readout, and the fingerprinting that *does* hash
/// lives in `lumit_project` where a wrong answer would cost a lost link.
#[cfg(feature = "media")]
type Stamp = (u64, Option<SystemTime>);

/// How many files' answers to keep. This holds a large project's footage whole
/// and evicts oldest-first past it, because correctness never depends on the
/// cache (docs/14 §5) — a miss is a probe.
#[cfg(feature = "media")]
const MAX_ENTRIES: usize = 8192;

/// How many probes may be waiting for the worker at once. Past this a request
/// is simply dropped: the file still probes, on whichever thread asks for it
/// first, and an unbounded queue of paths is not a thing to grow (docs/14 §5).
#[cfg(feature = "media")]
const MAX_QUEUED: usize = MAX_ENTRIES;

#[cfg(feature = "media")]
const WORKERS: usize = 4;

#[cfg(feature = "media")]
struct Entry {
    stamp: Stamp,
    probed: Probed,
    /// Whether the worker produced this, rather than a caller probing inline.
    /// Only the tests read it, and they read it to prove which of the two
    /// paths ran — a counter would have said "a probe happened somewhere",
    /// which is not the same claim.
    #[cfg_attr(not(test), allow(dead_code))]
    off_thread: bool,
}

#[cfg(feature = "media")]
#[derive(Default)]
struct Cache {
    by_path: HashMap<MediaSource, Entry>,
    order: VecDeque<MediaSource>,
    /// Sources handed to the worker and not yet answered, so a file asked for
    /// five times in one rebuild is queued once.
    queued: HashSet<MediaSource>,
    probing: HashSet<MediaSource>,
    absent: HashSet<MediaSource>,
}

#[cfg(feature = "media")]
fn cache() -> &'static Mutex<Cache> {
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(Cache::default()))
}

#[cfg(feature = "media")]
fn probe_ended() -> &'static Condvar {
    static ENDED: Condvar = Condvar::new();
    &ENDED
}

/// The generation queued work belongs to. [`clear`] bumps it, and the worker
/// drops any job stamped with an older one — the cancellation rule (docs/14
/// §6): a project that has closed must not have its files probed on the next
/// project's time.
#[cfg(feature = "media")]
fn generation() -> &'static AtomicU64 {
    static GENERATION: AtomicU64 = AtomicU64::new(0);
    &GENERATION
}

#[cfg(feature = "media")]
struct Job {
    src: MediaSource,
    generation: u64,
}

/// The workers' job channel, and with it their threads. Built on the first
/// [`request`], so a session that never imports footage never starts it.
#[cfg(feature = "media")]
fn jobs() -> Option<&'static Sender<Job>> {
    static JOBS: OnceLock<Option<Sender<Job>>> = OnceLock::new();
    JOBS.get_or_init(|| {
        let (tx, rx) = channel::<Job>();
        let rx = Arc::new(Mutex::new(rx));
        let started = (0..WORKERS).filter(|_| {
            let rx = rx.clone();
            std::thread::Builder::new()
                .name("lumit-probe".into())
                .spawn(move || run(&rx))
                .is_ok()
        });
        (started.count() > 0).then_some(tx)
    })
    .as_ref()
}

/// A worker's loop: probe what is asked for, skip what is stale, stop when the
/// sender is dropped (which only happens at process exit).
#[cfg(feature = "media")]
fn run(rx: &Mutex<Receiver<Job>>) {
    while let Some(job) = rx.lock().ok().and_then(|rx| rx.recv().ok()) {
        let wanted = job.generation == generation().load(Ordering::Relaxed);
        // A stamp is one `stat`; a file that is not there is not probed at all.
        let stamp = wanted.then(|| stamp_or_absent(&job.src)).flatten();
        let Some(stamp) = stamp else {
            unqueue(&job.src);
            continue;
        };
        // Somebody may have needed the answer before this got here, in which
        // case they probed it inline and the answer is already filed.
        if lookup(&job.src, stamp).is_some() {
            unqueue(&job.src);
            continue;
        }
        probe_once(&job.src, stamp, true);
        unqueue(&job.src);
    }
}

/// This file's length and modification time, or `None` when it is not a file
/// we can read at all — which is the same answer a probe of it would give.
#[cfg(feature = "media")]
fn stamp(src: &MediaSource) -> Option<Stamp> {
    let path = src.on_disk();
    // A file the browser build's page holds never changes under its path.
    #[cfg(target_arch = "wasm32")]
    if lumit_media::is_file(path) && lumit_ingress::files::len(path).is_err() {
        return Some((0, None));
    }
    let file = lumit_ingress::files::stamp(path)?;
    // A run still being exported is longer each time it is asked about.
    if src.sequence_fps.is_some() {
        return src.stamp_now().map(|(files, at)| (files, Some(at)));
    }
    Some(file)
}

#[cfg(feature = "media")]
fn stamp_or_absent(src: &MediaSource) -> Option<Stamp> {
    let stamp = stamp(src);
    if stamp.is_none() {
        if let Ok(mut held) = cache().lock() {
            if held.absent.len() < MAX_ENTRIES {
                held.absent.insert(src.clone());
            }
        }
    }
    stamp
}

#[cfg(feature = "media")]
fn probe_once(src: &MediaSource, stamp: Stamp, off_thread: bool) -> Probed {
    let Ok(mut held) = cache().lock() else {
        return probe_now(src);
    };
    loop {
        if let Some(entry) = held.by_path.get(src).filter(|e| e.stamp == stamp) {
            return entry.probed.clone();
        }
        if held.probing.insert(src.clone()) {
            break;
        }
        held = match probe_ended().wait(held) {
            Ok(held) => held,
            Err(_) => return probe_now(src),
        };
    }
    drop(held);
    struct Probing<'a>(&'a MediaSource);
    impl Drop for Probing<'_> {
        fn drop(&mut self) {
            if let Ok(mut held) = cache().lock() {
                held.probing.remove(self.0);
            }
            probe_ended().notify_all();
        }
    }
    let _probing = Probing(src);
    let probed = probe_now(src);
    store(src, stamp, probed.clone(), off_thread);
    probed
}

/// Open the container and read its statistics. The one place this crate calls
/// `lumit_media::probe::probe`.
#[cfg(feature = "media")]
fn probe_now(src: &MediaSource) -> Probed {
    match lumit_render::media_index::probe(src) {
        Ok(info) => Probed::Ready(Arc::new(info)),
        Err(_) => Probed::Unreadable,
    }
}

/// What is held for `path` at `stamp`, if anything. An entry filed against a
/// different stamp is not a hit: the file has changed since.
#[cfg(feature = "media")]
fn lookup(src: &MediaSource, stamp: Stamp) -> Option<Probed> {
    let held = cache().lock().ok()?;
    held.by_path
        .get(src)
        .filter(|e| e.stamp == stamp)
        .map(|e| e.probed.clone())
}

/// File an answer, evicting oldest-first to stay inside the budget, and take
/// the path off the queue in the same turn of the lock — so a queue that has
/// emptied means every answer is readable.
#[cfg(feature = "media")]
fn store(src: &MediaSource, stamp: Stamp, probed: Probed, off_thread: bool) {
    let Ok(mut held) = cache().lock() else {
        return;
    };
    held.queued.remove(src);
    held.absent.remove(src);
    let replaced = held
        .by_path
        .insert(
            src.clone(),
            Entry {
                stamp,
                probed,
                off_thread,
            },
        )
        .is_some();
    if !replaced {
        held.order.push_back(src.clone());
    }
    while held.order.len() > MAX_ENTRIES {
        let Some(oldest) = held.order.pop_front() else {
            break;
        };
        held.by_path.remove(&oldest);
    }
}

#[cfg(feature = "media")]
fn unqueue(src: &MediaSource) {
    if let Ok(mut held) = cache().lock() {
        held.queued.remove(src);
    }
}

/// A file layer is probed as the artboard it lives on: the layer is read at
/// the artboard's own size, so every layer of one artboard shares one answer.
#[cfg(feature = "media")]
fn whole_file(mut src: MediaSource) -> MediaSource {
    if cfg!(target_arch = "wasm32") && lumit_media::psd::is_psd(src.on_disk()) {
        src.source_layer = src.source_layer.map(|_| Default::default());
        return src;
    }
    let piece = src
        .source_layer
        .and_then(|l| l.ai)
        .is_some_and(lumit_media::ai::is_piece);
    if !(piece && lumit_media::ai::is_ai(src.on_disk())) {
        src.source_layer = src.source_layer.filter(|l| l.artboard != 0).map(|l| {
            lumit_core::file_layer::FileLayer {
                artboard: l.artboard,
                ..Default::default()
            }
        });
    }
    src
}

/// Ask the worker to probe `path` in the background. Returns at once, always.
///
/// A file already queued, or queued past the budget, is not queued again.
/// Nothing depends on this having run: it only decides whether
/// [`ensure_probed`] finds its answer waiting or pays for it.
#[cfg(feature = "media")]
pub(crate) fn request(src: impl Into<MediaSource>) {
    let src = whole_file(src.into());
    // A 3D model is read by its own reader, never by FFmpeg.
    if lumit_scene::is_model(&src.path) {
        return;
    }
    {
        let Ok(mut held) = cache().lock() else {
            return;
        };
        if held.queued.len() >= MAX_QUEUED || !held.queued.insert(src.clone()) {
            return;
        }
    }
    let job = Job {
        src: src.clone(),
        generation: generation().load(Ordering::Relaxed),
    };
    match jobs() {
        // A worker thread that could not be spawned leaves the queue
        // marker behind and would block this path for the session, so it
        // is taken back off.
        None => unqueue(&src),
        Some(tx) => {
            if tx.send(job).is_err() {
                unqueue(&src);
            }
        }
    }
}

/// The same call in a build with no decoder, where there is nothing to probe
/// and so nothing to do. It still takes whatever the caller has — a path, a
/// `MediaSource` — because the callers are the same callers, and the
/// documented promise ("nothing depends on this having run") is the promise
/// that lets this be empty rather than a stub that pretends to queue.
#[cfg(not(feature = "media"))]
pub(crate) fn request<T>(_src: T) {}

/// This file's vital statistics, probing here and now when the worker has not
/// already. `None` when the file is missing or will not read.
///
/// The synchronous fallback the whole design rests on: whatever the worker has
/// or has not done, this returns exactly what `lumit_media::probe::probe` would
/// have returned for the file as it is on disk right now.
#[cfg(feature = "media")]
pub(crate) fn ensure_probed(
    src: impl Into<MediaSource>,
) -> Option<Arc<lumit_media::probe::MediaProbe>> {
    let src = whole_file(src.into());
    let stamp = stamp_or_absent(&src)?;
    let probed = match lookup(&src, stamp) {
        Some(hit) => hit,
        None => probe_once(&src, stamp, false),
    };
    match probed {
        Probed::Ready(info) => Some(info),
        Probed::Unreadable => None,
    }
}

/// Whether this file reads as footage: it probes, and any picture in it has a
/// size. A picture with no size is one FFmpeg found but could not read.
#[cfg(feature = "media")]
pub(crate) fn reads(src: impl Into<MediaSource>) -> bool {
    let src = src.into();
    // A 3D model has its own reader, so FFmpeg's probe says nothing about it.
    if lumit_scene::is_model(&src.path) {
        return true;
    }
    ensure_probed(src).is_some_and(|info| {
        info.video
            .as_ref()
            .is_none_or(|v| v.width > 0 && v.height > 0)
    })
}

/// This file's vital statistics as they were last read, without asking
/// the disk whether the file has changed since. Probed here and now, as
/// [`ensure_probed`] does it, only when nothing is held.
///
/// For a read made once for every clip of a composition. The honest check is
/// a `stat` a time, and two thousand of them on the interface's thread were
/// a third of a second after every edit of a long cut. What such a read
/// wants is how long the source runs, which changes only when the file is
/// replaced. A replaced file is noticed by the next read that does ask the
/// disk, the Project panel's status among them, and its new answer is the one
/// held from then on.
#[cfg(feature = "media")]
pub(crate) fn held_or_probed(
    src: impl Into<MediaSource>,
) -> Option<Arc<lumit_media::probe::MediaProbe>> {
    let src = src.into();
    held(src.clone()).or_else(|| ensure_probed(src))
}

#[cfg(feature = "media")]
pub(crate) fn last_known(src: &MediaSource) -> Option<Probed> {
    let src = whole_file(src.clone());
    let known = cache().lock().ok().and_then(|held| {
        let entry = held.by_path.get(&src).map(|entry| entry.probed.clone());
        entry.or_else(|| held.absent.contains(&src).then_some(Probed::Unreadable))
    })?;
    (matches!(known, Probed::Ready(_)) || jobs().is_some()).then_some(known)
}

pub(crate) fn drawn_length(
    state: &crate::api::state::LumitBridgeState,
    doc: &lumit_core::model::Document,
    source: lumit_core::sequence::ClipSource,
) -> Option<lumit_core::time::Rational> {
    #[cfg(feature = "media")]
    if let lumit_core::sequence::ClipSource::Footage(id) = source {
        let lumit_core::model::ProjectItem::Footage(f) = doc.item(id)? else {
            return None;
        };
        let place = FootageReference::stored_path(state.path.as_deref(), f)?;
        let stored = FootageReference::source_file(place, f);
        let found = match last_known(&stored) {
            Some(Probed::Unreadable) => None,
            Some(Probed::Ready(info)) if !f.media.absolute_path.is_empty() => Some(info),
            _ => FootageReference::resolve_source(state, f).and_then(held_or_probed),
        };
        if found.is_none() {
            request(stored);
        }
        return lumit_core::time::Rational::from_f64_on_grid(found?.duration_seconds, 1000).ok();
    }
    crate::editorial_placement::sources::Source::read(state.path.as_deref(), doc, source)
        .span
        .duration()
}

#[cfg(feature = "media")]
pub(crate) fn held(src: impl Into<MediaSource>) -> Option<Arc<lumit_media::probe::MediaProbe>> {
    let src = whole_file(src.into());
    match &cache().lock().ok()?.by_path.get(&src)?.probed {
        Probed::Ready(info) => Some(info.clone()),
        Probed::Unreadable => None,
    }
}

/// Forget everything probed so far and cancel whatever is queued. Called when a
/// project closes: the next project's files are different files, and answers
/// nobody will ask for are memory held for nothing.
pub(crate) fn clear() {
    #[cfg(feature = "media")]
    {
        generation().fetch_add(1, Ordering::Relaxed);
        if let Ok(mut held) = cache().lock() {
            held.by_path.clear();
            held.order.clear();
            held.queued.clear();
            held.absent.clear();
        }
    }
}

/// Whether `path`'s held answer came from the worker (`Some(true)`), from a
/// caller probing inline (`Some(false)`), or is not held at all (`None`).
///
/// Tests only: what makes "the async path ran" and "the fallback ran" separate,
/// checkable claims rather than one counter that cannot tell them apart.
#[cfg(all(test, feature = "media"))]
pub(crate) fn probed_off_thread(path: &std::path::Path) -> Option<bool> {
    let held = cache().lock().ok()?;
    held.by_path
        .get(&MediaSource::file(path))
        .map(|e| e.off_thread)
}

#[cfg(feature = "media")]
pub(crate) fn editorial_span(
    info: &lumit_media::probe::MediaProbe,
) -> lumit_core::sequence::placement::SourceSpan {
    use lumit_core::sequence::placement::SourceSpan;
    if info.has_picture() && !info.runs_as_video() && info.audio.is_none() {
        SourceSpan::Open
    } else {
        duration(info).map_or(SourceSpan::Unknown, SourceSpan::Finite)
    }
}

#[cfg(feature = "media")]
pub(crate) fn duration(
    info: &lumit_media::probe::MediaProbe,
) -> Option<lumit_core::time::Rational> {
    use lumit_core::time::{CompTime, FrameRate, Rational};
    let length = Rational::from_f64_on_grid(info.duration_seconds, Rational::FLICK_DEN).ok()?;
    let video = info
        .video
        .as_ref()
        .and_then(|v| FrameRate::new(v.fps_num.try_into().ok()?, v.fps_den.try_into().ok()?).ok());
    let audio = info
        .audio
        .as_ref()
        .and_then(|a| FrameRate::new(a.sample_rate.try_into().ok()?, 1).ok());
    let unit = Rational::new(1, 1_000_000).ok()?;
    for grid in video.into_iter().chain(audio) {
        let n = grid.nearest_frame_at(CompTime(length));
        if n > 0 {
            if let Ok(CompTime(exact)) = grid.time_of_frame(n) {
                if exact
                    .max(length)
                    .checked_sub(exact.min(length))
                    .is_ok_and(|gap| gap <= unit)
                {
                    return Some(exact);
                }
            }
        }
    }
    Some(length)
}

#[cfg(all(test, feature = "media"))]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    /// One at a time. The cache is process-wide, and [`clear`] empties it, so
    /// two of these tests overlapping could have one wipe the answer the other
    /// had just watched arrive. Nothing outside this module clears it.
    fn serially() -> std::sync::MutexGuard<'static, ()> {
        static SERIAL: Mutex<()> = Mutex::new(());
        // A test that fails while holding the guard poisons it; the next test
        // should still run rather than fail for the first one's reason.
        SERIAL.lock().unwrap_or_else(|held| held.into_inner())
    }

    /// Spin until `path` has an answer, up to two seconds. Returns whether one
    /// arrived — a bounded wait rather than a sleep, so the test is as quick as
    /// the machine is and still cannot hang the suite.
    fn wait_for(path: &std::path::Path) -> bool {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while std::time::Instant::now() < deadline {
            if stamp(&MediaSource::file(path))
                .and_then(|s| lookup(&MediaSource::file(path), s))
                .is_some()
            {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        false
    }

    #[test]
    fn a_requested_file_is_probed_off_thread() {
        let _serial = serially();
        let dir = tempfile::tempdir().expect("temp dir");
        let Some(clip) = lumit_media::index::tests_support::fixture(dir.path()) else {
            return;
        };

        request(&clip);
        assert!(wait_for(&clip), "the worker answers within two seconds");
        assert_eq!(
            probed_off_thread(&clip),
            Some(true),
            "the answer came from the worker, not from a caller probing inline"
        );

        let info = ensure_probed(&clip).expect("the fixture probes");
        assert!(info.video.is_some(), "the fixture has a video stream");
        assert_eq!(
            probed_off_thread(&clip),
            Some(true),
            "reading it back did not re-probe it"
        );
    }

    #[test]
    fn layers_of_one_file_asked_about_at_once_share_one_probe() {
        let _serial = serially();
        let dir = tempfile::tempdir().expect("temp dir");
        let Some(clip) = lumit_media::index::tests_support::fixture(dir.path()) else {
            return;
        };
        let start = Arc::new(std::sync::Barrier::new(8));
        let asks: Vec<_> = (0..8)
            .map(|_| {
                let (clip, start) = (clip.clone(), start.clone());
                std::thread::spawn(move || {
                    start.wait();
                    ensure_probed(&clip)
                })
            })
            .collect();
        let answers: Vec<_> = asks
            .into_iter()
            .map(|ask| {
                ask.join()
                    .expect("the ask ends")
                    .expect("every ask is answered")
            })
            .collect();
        assert!(
            answers.iter().all(|a| Arc::ptr_eq(a, &answers[0])),
            "one probe answered them all"
        );
    }

    #[test]
    fn a_file_that_will_not_read_answers_none() {
        let _serial = serially();
        let dir = tempfile::tempdir().expect("temp dir");
        let text = dir.path().join("notes.txt");
        std::fs::write(&text, b"not a container").expect("write");

        assert!(ensure_probed(&text).is_none());
        assert!(matches!(
            lookup(
                &MediaSource::file(&text),
                stamp(&MediaSource::file(&text)).expect("stamped")
            ),
            Some(Probed::Unreadable)
        ));

        let absent = dir.path().join("nothing.mp4");
        assert!(ensure_probed(&absent).is_none());
        assert_eq!(
            probed_off_thread(&absent),
            None,
            "a file that is not there is not remembered as one that would not read"
        );

        let missing = MediaSource::file(&absent);
        assert!(matches!(last_known(&missing), Some(Probed::Unreadable)));
        std::fs::write(&absent, b"back, and still not a container").expect("write");
        let read = (0..400).any(|_| {
            request(&missing);
            std::thread::sleep(std::time::Duration::from_millis(5));
            probed_off_thread(&absent).is_some()
        });
        assert!(read, "a file that comes back is read again");
    }

    #[test]
    fn a_changed_file_is_not_served_from_the_cache() {
        let _serial = serially();
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("clip.txt");
        std::fs::write(&path, b"one").expect("write");
        assert!(ensure_probed(&path).is_none());
        let first = stamp(&MediaSource::file(&path)).expect("stamped");

        // A longer file: a different stamp, whatever the clock's resolution.
        std::fs::write(&path, b"a longer body entirely").expect("rewrite");
        let second = stamp(&MediaSource::file(&path)).expect("stamped again");
        assert_ne!(first, second);
        assert!(
            lookup(&MediaSource::file(&path), second).is_none(),
            "the held answer belongs to the file that was there before"
        );
    }
}
