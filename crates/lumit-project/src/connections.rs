use lumit_core::connections::{computer, key, permits, set_known};
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

static UNSAVED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

fn folder() -> Option<PathBuf> {
    Some(
        crate::dirs::project_dirs()?
            .data_local_dir()
            .join("computers"),
    )
}

fn record(folder: &Path, name: &str) -> PathBuf {
    folder.join(blake3::hash(name.as_bytes()).to_hex().as_str())
}

fn read(folder: &Path) -> BTreeSet<String> {
    fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            if !entry.file_type().ok()?.is_file() || entry.metadata().ok()?.len() > 1024 {
                return None;
            }
            let path = entry.path();
            let name = fs::read_to_string(&path).ok()?;
            (lumit_core::connections::valid_computer(&name) && record(folder, &name) == path)
                .then_some(name)
        })
        .collect()
}

fn unsaved() -> MutexGuard<'static, BTreeSet<String>> {
    UNSAVED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn list(unsaved: &BTreeSet<String>) -> BTreeSet<String> {
    let mut names = folder().map_or_else(BTreeSet::new, |dir| read(&dir));
    names.extend(unsaved.iter().cloned());
    names
}

fn save(unsaved: &mut BTreeSet<String>) -> io::Result<()> {
    let folder = folder().ok_or(io::ErrorKind::NotFound)?;
    fs::create_dir_all(&folder)?;
    while let Some(name) = unsaved.first() {
        fs::write(record(&folder, name), name)?;
        unsaved.pop_first();
    }
    Ok(())
}

pub fn known() -> Vec<String> {
    let unsaved = unsaved();
    let names = list(&unsaved);
    set_known(names.clone());
    names.into_iter().collect()
}

pub fn picked<'a>(paths: impl IntoIterator<Item = &'a str>) -> bool {
    let names: BTreeSet<_> = paths
        .into_iter()
        .filter_map(computer)
        .map(|host| key(&host.name))
        .collect();
    if names.is_empty() {
        return false;
    }
    let mut unsaved = unsaved();
    let mut known = list(&unsaved);
    let new: Vec<_> = names
        .into_iter()
        .filter(|name| known.insert(name.clone()))
        .collect();
    let changed = !new.is_empty();
    set_known(known);
    unsaved.extend(new);
    let _ = save(&mut unsaved);
    changed
}

pub fn start<'a>(chosen: impl IntoIterator<Item = &'a str>) {
    let done = folder().map(|dir| dir.join("chosen"));
    if !done.as_deref().is_some_and(Path::exists) {
        picked(chosen);
        if let (Ok(()), Some(done)) = (save(&mut unsaved()), done) {
            let _ = fs::write(done, "");
        }
    }
    known();
}

pub fn forget(name: &str) -> io::Result<Vec<String>> {
    let mut unsaved = unsaved();
    let name = key(name);
    let unwritten = unsaved.remove(&name);
    let removed = folder().map_or(Ok(()), |dir| fs::remove_file(record(&dir, &name)));
    if let Err(e) = removed {
        if !unwritten && e.kind() != io::ErrorKind::NotFound {
            return Err(e);
        }
    }
    let names = list(&unsaved);
    set_known(names.clone());
    Ok(names.into_iter().collect())
}

#[must_use]
pub fn opening(path: &Path) -> Option<PathBuf> {
    if !picked(path.to_str()) {
        known();
    }
    behind_link(path.to_path_buf())
}

#[must_use]
pub fn chosen_before(path: &Path) -> Option<PathBuf> {
    known();
    if !permits(path) {
        return None;
    }
    behind_link(path.to_path_buf())
}

#[must_use]
pub fn behind_link(path: PathBuf) -> Option<PathBuf> {
    let mut real = path.clone();
    for _ in 0..32 {
        let Ok(to) = fs::read_link(&real) else {
            return match real == path || cfg!(windows) {
                true => Some(real),
                false => fs::canonicalize(&real).ok().or(Some(path)),
            };
        };
        let next = real.parent().unwrap_or(Path::new("")).join(&to);
        let allowed = || permits(&to) && permits(&next);
        if !allowed() {
            known();
            if !allowed() {
                return None;
            }
        }
        real = match cfg!(windows) {
            true => std::path::absolute(&next).unwrap_or(next),
            false => next,
        };
    }
    None
}
