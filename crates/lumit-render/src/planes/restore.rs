use super::{
    cache_dir, install, jobs, read_sidecar, steady, Jobs, PlaneJob, PlaneKey, PlaneRun, Progress,
};
use std::sync::Arc;
use uuid::Uuid;

pub(super) fn begin(instance: Uuid) -> Option<Arc<()>> {
    let mut held = jobs().lock().ok()?;
    reserve(&mut held, instance)
}

pub(super) fn schedule(batch: Vec<PlaneJob>) -> Vec<(Uuid, Option<PlaneKey>, Arc<()>)> {
    let Ok(mut held) = jobs().lock() else {
        return Vec::new();
    };
    batch
        .into_iter()
        .filter_map(|job| Some((job.instance, job.key, reserve(&mut held, job.instance)?)))
        .collect()
}

fn reserve(held: &mut Jobs, instance: Uuid) -> Option<Arc<()>> {
    if held.running.as_ref().is_some_and(|(id, _)| *id == instance) {
        return None;
    }
    let ticket = Arc::new(());
    held.warming.insert(instance, Arc::downgrade(&ticket));
    Some(ticket)
}

pub(super) fn read(instance: Uuid, key: Option<PlaneKey>, ticket: &Arc<()>) {
    if !jobs()
        .lock()
        .is_ok_and(|held| current(&held, instance, ticket))
    {
        return;
    }
    let hit = key
        .zip(cache_dir())
        .and_then(|(key, dir)| read_sidecar(&dir, key));
    complete(instance, ticket, hit);
}

pub(super) fn complete(instance: Uuid, ticket: &Arc<()>, hit: Option<PlaneRun>) {
    let prepared = hit.map(|run| {
        let fit = steady::fit(&run.records);
        (run, fit)
    });
    let Ok(mut held) = jobs().lock() else {
        return;
    };
    if !current(&held, instance, ticket) {
        return;
    }
    held.warming.remove(&instance);
    if let Some((run, fit)) = prepared {
        install(instance, run, fit);
        held.progress.insert(instance, Progress::Restored);
    }
}

fn current(held: &Jobs, instance: Uuid, ticket: &Arc<()>) -> bool {
    held.warming
        .get(&instance)
        .and_then(|pending| pending.upgrade())
        .is_some_and(|pending| Arc::ptr_eq(&pending, ticket))
}
