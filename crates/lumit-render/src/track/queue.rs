use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use uuid::Uuid;

use super::{run, Job, Progress, Requested};

pub(super) struct Jobs {
    pub(super) warming: crate::retained::Warming,
    pub(super) running: Option<(Uuid, Arc<AtomicBool>)>,
    pub(super) waiting: VecDeque<Job>,
    pub(super) progress: HashMap<Uuid, Progress>,
}

pub(super) fn jobs() -> &'static Mutex<Jobs> {
    static JOBS: OnceLock<Mutex<Jobs>> = OnceLock::new();
    JOBS.get_or_init(|| {
        Mutex::new(Jobs {
            warming: Default::default(),
            running: None,
            waiting: Default::default(),
            progress: HashMap::new(),
        })
    })
}

pub(crate) fn start(media: Uuid, work: impl FnOnce(&AtomicBool) + Send + 'static) -> Requested {
    match claim(media) {
        Ok(cancel) => launch(media, cancel, work),
        Err(why) => why,
    }
}

fn claim(media: Uuid) -> Result<Arc<AtomicBool>, Requested> {
    let mut held = jobs().lock().map_err(|_| Requested::Refused)?;
    if held.running.is_some() {
        return Err(Requested::Busy);
    }
    let cancel = Arc::new(AtomicBool::new(false));
    held.running = Some((media, Arc::clone(&cancel)));
    held.progress.insert(media, Progress::Queued);
    Ok(cancel)
}

fn launch(
    media: Uuid,
    cancel: Arc<AtomicBool>,
    work: impl FnOnce(&AtomicBool) + Send + 'static,
) -> Requested {
    let spawned = crate::drawing_thread::start("lumit-track", move || work(&cancel));
    if spawned.is_err() {
        finish(media, None);
        return Requested::Refused;
    }
    Requested::Started
}

pub(super) fn next(job: Job) -> Requested {
    let Ok(mut held) = jobs().lock() else {
        return Requested::Refused;
    };
    held.waiting.retain(|waiting| waiting.media != job.media);
    held.progress.insert(job.media, Progress::Queued);
    held.waiting.push_front(job);
    drop(held);
    start_waiting();
    Requested::Started
}

fn start_waiting() {
    let taken = jobs().lock().ok().and_then(|mut held| {
        if held.running.is_some() {
            return None;
        }
        let job = held.waiting.pop_front()?;
        let cancel = Arc::new(AtomicBool::new(false));
        held.running = Some((job.media, Arc::clone(&cancel)));
        Some((job, cancel))
    });
    if let Some((job, cancel)) = taken {
        launch(job.media, cancel, move |cancel| run(job, cancel));
    }
}

pub(crate) fn report(media: Uuid, step: Progress) {
    if let Ok(mut held) = jobs().lock() {
        let stopped =
            |(id, flag): &(Uuid, Arc<AtomicBool>)| *id == media && flag.load(Ordering::Relaxed);
        if !held.running.as_ref().is_some_and(stopped) {
            held.progress.insert(media, step);
        }
    }
}

pub(crate) fn finish(media: Uuid, outcome: Option<Progress>) {
    release(media, outcome);
    start_waiting();
}

fn release(media: Uuid, outcome: Option<Progress>) {
    let Ok(mut held) = jobs().lock() else {
        return;
    };
    let ours = held.running.take_if(|(id, _)| *id == media);
    let dropped = ours.is_some_and(|(_, flag)| flag.load(Ordering::Relaxed));
    if dropped && !held.progress.contains_key(&media) {
        return;
    }
    match outcome {
        Some(step) => held.progress.insert(media, step),
        None => held.progress.remove(&media),
    };
}
