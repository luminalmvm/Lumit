use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::SystemTime;

use super::{read_sidecar, PlaneKey, PlaneRun};

type File = (PathBuf, u64, SystemTime);

static READ: Mutex<Vec<(File, Weak<PlaneRun>)>> = Mutex::new(Vec::new());

fn file(dir: &Path, key: PlaneKey) -> Option<File> {
    let path = dir.join(key.file_name());
    let now = std::fs::metadata(&path).ok()?;
    Some((path, now.len(), now.modified().ok()?))
}

fn keep(file: File, run: &Arc<PlaneRun>) {
    if let Ok(mut read) = READ.lock() {
        read.retain(|(other, held)| other.0 != file.0 && held.strong_count() > 0);
        read.push((file, Arc::downgrade(run)));
    }
}

pub(super) fn read(dir: &Path, key: PlaneKey) -> Option<Arc<PlaneRun>> {
    let file = file(dir, key)?;
    let held = || {
        let read = READ.lock().ok()?;
        read.iter().find(|(of, _)| *of == file)?.1.upgrade()
    };
    if let Some(run) = held() {
        return Some(run);
    }
    let run = Arc::new(read_sidecar(dir, key)?);
    keep(file, &run);
    Some(run)
}

pub(super) fn written(dir: &Path, key: PlaneKey, run: &Arc<PlaneRun>) {
    if let Some(file) = file(dir, key) {
        keep(file, run);
    }
}

pub(super) fn own(dir: &Path, key: PlaneKey, run: Arc<PlaneRun>) -> Option<PlaneRun> {
    Arc::try_unwrap(run).ok().or_else(|| read_sidecar(dir, key))
}
