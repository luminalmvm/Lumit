use std::path::Path;
use std::sync::{Arc, Mutex, Weak};

use super::{decode, read_sidecar, record_to_run, PlaneKey, PlaneRun};

type Entry = (PlaneKey, blake3::Hash, Weak<PlaneRun>);

static READ: Mutex<Vec<Entry>> = Mutex::new(Vec::new());

pub(super) fn read(dir: &Path, key: PlaneKey) -> Option<Arc<PlaneRun>> {
    let bytes = std::fs::read(dir.join(key.file_name())).ok()?;
    let digest = blake3::hash(&bytes);
    let held = || {
        let read = READ.lock().ok()?;
        read.iter()
            .find(|(of, hash, _)| *of == key && *hash == digest)?
            .2
            .upgrade()
    };
    if let Some(run) = held() {
        return Some(run);
    }
    let run = Arc::new(record_to_run(decode(&bytes, key)?)?);
    if let Ok(mut read) = READ.lock() {
        read.retain(|(_, _, held)| held.strong_count() > 0);
        read.push((key, digest, Arc::downgrade(&run)));
    }
    Some(run)
}

pub(super) fn own(dir: &Path, key: PlaneKey, run: Arc<PlaneRun>) -> Option<PlaneRun> {
    Arc::try_unwrap(run).ok().or_else(|| read_sidecar(dir, key))
}
