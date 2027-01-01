use lumit_core::connections::permits;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

static ALLOWED: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

fn session() -> MutexGuard<'static, BTreeSet<PathBuf>> {
    ALLOWED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn record(path: &Path) -> Option<PathBuf> {
    if !permits(path) {
        return None;
    }
    let mut contents = blake3::Hasher::new();
    contents.update_reader(fs::File::open(path).ok()?).ok()?;
    let folder = crate::dirs::project_dirs()?
        .data_local_dir()
        .join("converted");
    Some(folder.join(contents.finalize().to_hex().as_str()))
}

pub fn allow(path: &Path) {
    session().insert(path.to_path_buf());
}

#[must_use]
pub fn allowed(path: &Path) -> bool {
    let here = session().contains(path);
    let record = record(path);
    if record.as_deref().is_some_and(Path::is_file) {
        allow(path);
        return true;
    }
    if let (true, Some(record)) = (here, record) {
        let _ = record.parent().map(fs::create_dir_all);
        let _ = fs::write(record, "");
    }
    here
}

pub fn closed() {
    session().clear();
}
