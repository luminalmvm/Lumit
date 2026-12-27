use super::*;

pub(super) fn report(instance: Uuid, step: Progress) {
    if let Ok(mut held) = jobs().lock() {
        held.progress.insert(instance, step);
    }
}

pub(super) fn finish(instance: Uuid, outcome: Option<Progress>, owns_slot: bool) {
    if let Ok(mut held) = jobs().lock() {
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

    if !owns_slot
        && jobs()
            .lock()
            .is_ok_and(|held| held.running.as_ref().is_some_and(|(i, _)| *i == instance))
    {
        return;
    }

    let mut resume = None;
    let found = dir
        .as_deref()
        .and_then(|d| Some((d, filed::filed(d, &job)?)));
    if let Some(hit) = found.and_then(|(d, key)| shared::read(d, key)) {
        let satisfied = match job.stop_after {
            Some(s) => hit.plane(s).is_some(),
            None => hit.covers(job.range.unwrap_or((0, i64::MAX))),
        };
        let rendered = key.is_some_and(|k| k.rendered);
        if !job.analyse || (satisfied && !rendered && job.folder.is_none()) {
            publish(instance, hit);
            finish(instance, Some(Progress::Done), owns_slot);
            return;
        }
        resume = found
            .filter(|(_, named)| !rendered && key == Some(*named))
            .and_then(|(d, key)| shared::own(d, key, hit));
    }
    if !job.analyse {
        finish(instance, None, owns_slot);
        return;
    }

    let mut model = lazy::Lazy::new(job.settings);

    match analyse(job, resume, &mut model, cancel, &|step| {
        report(instance, step);
    }) {
        Ok((run, ended)) => {
            let run = Arc::new(run);
            if let (Some(key), Some(dir)) = (key, dir.as_deref()) {
                write_sidecar(dir, key, &run);
            }
            publish(instance, run);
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
