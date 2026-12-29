use super::*;

pub(super) fn report(instance: Uuid, step: Progress) {
    if let Ok(mut held) = jobs().lock() {
        if !closed(&held, instance) {
            held.progress.insert(instance, step);
        }
    }
}

/// Take the job off the running slot and publish its outcome. `None` **forgets**
/// the instance: a warm pass that found nothing has nothing to say about it.
///
/// Only the job that claimed the slot may give it back, and only it may wipe a
/// reading. A project reopened part-way through an analysis warms the very
/// instance being read, out of the same file the ids came from, and a warm pass
/// answering for it used to hand the running job's slot away and delete its
/// progress (§9).
pub(super) fn finish(instance: Uuid, outcome: Option<Progress>, owns_slot: bool) {
    if let Ok(mut held) = jobs().lock() {
        if closed(&held, instance) {
            if owns_slot {
                held.running = None;
            }
            return;
        }
        if owns_slot && held.running.as_ref().is_some_and(|(i, _)| *i == instance) {
            held.running = None;
        }
        match outcome {
            Some(step) => {
                held.progress.insert(instance, step);
            }
            None if owns_slot => {
                held.progress.remove(&instance);
            }
            None => {}
        }
    }
}

pub(crate) fn run(job: PlaneJob, cancel: &AtomicBool) {
    let instance = job.instance;
    let owns_slot = job.owns_slot;
    let key = job.key;
    let dir = cache_dir();

    // A warm pass says nothing at all about an instance that is being read
    // right now: the run in flight is the newer answer and publishes its own.
    if !owns_slot
        && jobs()
            .lock()
            .is_ok_and(|held| held.running.as_ref().is_some_and(|(i, _)| *i == instance))
    {
        return;
    }

    // What a cancelled run left behind, when this Analyse is the one that
    // carries on from it.
    let mut resume = None;
    let found = dir
        .as_deref()
        .and_then(|d| Some((d, filed::filed(d, &job).or_else(|| filed::lent(d, &job))?)));
    if let Some((from, hit)) = found.and_then(|(d, key)| Some((key, shared::read(d, key)?))) {
        filed::note(key, from);
        // A whole run answers anybody, and a partial one answers a warm pass.
        // An **Analyse** over a partial run falls through instead, which is the
        // resume a cancelled run is owed.
        let satisfied = match job.stop_after {
            Some(s) => hit.plane(s).is_some(),
            None => hit.covers(job.range.unwrap_or((0, i64::MAX))),
        };
        // A comp answers a warm pass and nobody else: it may have been edited
        // since the file was written, and Analyse is how it is read again.
        let rendered = key.is_some_and(|k| k.rendered.is_some());
        // A folder is filled by Analyse, so a press with one set always goes
        // on to the frames, where the kept ones cost a file check each.
        if !job.analyse || (satisfied && !rendered && job.folder.is_none()) {
            store(instance, hit, owns_slot, cancel);
            if owns_slot {
                finish(instance, Some(Progress::Done), true);
            }
            return;
        }
        // Its frames were read by this model under this key, which is the whole
        // of what makes a plane what it is, so they are offered to the run that
        // carries on from them. What may actually be kept is [`analyse`]'s to
        // say. A comp's are not offered, for the reason above.
        resume = found
            .filter(|(_, named)| !rendered && key == Some(*named))
            .and_then(|(d, key)| shared::own(d, key, hit));
    }
    if !job.analyse {
        // A warm pass found nothing. That is not a failure and must not look
        // like one: nobody asked for this shot to be read.
        finish(instance, None, owns_slot);
        return;
    }

    // Opened on this thread once the frames are, and dropped at the end of this
    // function, never held between analyses or behind a shared lock (§6.1).
    let mut model = lazy::Lazy::new(job.settings);

    match analyse(job, resume, &mut model, cancel, &|step| {
        report(instance, step);
    }) {
        Ok((run, ended)) => {
            let run = Arc::new(run);
            // Written before the store is filled, so a run the interface can
            // see is a run the next time the project is opened will find. A
            // **cancelled** run is cached like any other: its frames are
            // correct and correctly named, and re-deriving them would take the
            // same minutes to reach the same place.
            if let (Some(key), Some(dir)) = (key, dir.as_deref()) {
                write_sidecar(dir, key, &run);
                filed::note(Some(key), key);
            }
            store(instance, run, owns_slot, cancel);
            finish(
                instance,
                Some(match ended {
                    None => Progress::Done,
                    Some(PlaneFailure::Cancelled) => Progress::Cancelled,
                    Some(why) => Progress::Failed(why),
                }),
                owns_slot,
            );
        }
        Err(e) => finish(instance, Some(Progress::Failed(e)), owns_slot),
    }
}

fn closed(held: &Jobs, instance: Uuid) -> bool {
    held.running
        .as_ref()
        .is_some_and(|(id, flag)| *id == instance && flag.load(Ordering::Relaxed))
        && !held.progress.contains_key(&instance)
}

pub(super) fn store(instance: Uuid, run: Arc<PlaneRun>, owns_slot: bool, cancel: &AtomicBool) {
    run.fit.get_or_init(|| steady::fit(&run.records));
    let Ok(mut held) = jobs().lock() else {
        return;
    };
    if closed(&held, instance) {
        return;
    }
    if !owns_slot {
        if cancel.load(Ordering::Relaxed)
            || held.running.as_ref().is_some_and(|(id, _)| *id == instance)
        {
            return;
        }
        held.progress.insert(instance, Progress::Done);
    }
    publish(instance, run);
}
