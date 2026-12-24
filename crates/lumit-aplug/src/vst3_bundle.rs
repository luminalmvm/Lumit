use std::path::{Path, PathBuf};

#[must_use]
pub fn payload(bundle: &Path) -> Option<PathBuf> {
    if bundle.is_file() {
        return Some(bundle.to_path_buf());
    }
    let contents = bundle.join("Contents");
    let named = bundle.file_stem()?;
    architecture_folders()
        .iter()
        .find_map(|folder| binary_in(&contents.join(folder), named))
}

fn architecture_folders() -> &'static [&'static str] {
    if cfg!(target_os = "macos") {
        &["MacOS"]
    } else if cfg!(all(target_os = "windows", target_arch = "aarch64")) {
        &["arm64-win", "arm64x-win"]
    } else if cfg!(target_os = "windows") {
        &["x86_64-win"]
    } else if cfg!(target_arch = "aarch64") {
        &["aarch64-linux"]
    } else {
        &["x86_64-linux"]
    }
}

fn binary_in(dir: &Path, named: &std::ffi::OsStr) -> Option<PathBuf> {
    let ending = if cfg!(target_os = "windows") {
        Some("vst3")
    } else if cfg!(target_os = "macos") {
        None
    } else {
        Some("so")
    };
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file())
        .collect();
    files.sort_by_cached_key(|path| {
        let kind = path.extension().and_then(|ext| ext.to_str());
        let ends = kind.map(str::to_ascii_lowercase).as_deref() == ending;
        let stem = if ending.is_some() {
            path.file_stem()
        } else {
            path.file_name()
        };
        (!ends, stem != Some(named), path.clone())
    });
    files.into_iter().next()
}
