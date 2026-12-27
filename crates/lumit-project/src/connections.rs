use lumit_core::connections::{computer, key, permits, set_known};
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

static SETTINGS: Mutex<()> = Mutex::new(());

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

pub fn known() -> Vec<String> {
    let _guard = SETTINGS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let names = folder().map_or_else(BTreeSet::new, |dir| read(&dir));
    set_known(names.clone());
    names.into_iter().collect()
}

pub fn picked<'a>(paths: impl IntoIterator<Item = &'a str>) -> io::Result<bool> {
    let names: BTreeSet<_> = paths
        .into_iter()
        .filter_map(computer)
        .map(|host| key(&host.name))
        .collect();
    if names.is_empty() {
        return Ok(false);
    }
    let _guard = SETTINGS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let folder = folder().ok_or(io::ErrorKind::NotFound)?;
    fs::create_dir_all(&folder)?;
    let mut known = read(&folder);
    let mut changed = false;
    for name in names {
        if !known.contains(&name) {
            fs::write(record(&folder, &name), &name)?;
            known.insert(name);
            changed = true;
        }
    }
    set_known(known);
    Ok(changed)
}

pub fn forget(name: &str) -> io::Result<Vec<String>> {
    let _guard = SETTINGS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let folder = folder().ok_or(io::ErrorKind::NotFound)?;
    match fs::remove_file(record(&folder, &key(name))) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
        other => other?,
    }
    let names = read(&folder);
    set_known(names.clone());
    Ok(names.into_iter().collect())
}

#[must_use]
pub fn opening(path: &Path) -> Option<PathBuf> {
    if !matches!(picked(path.to_str()), Ok(true)) {
        known();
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
