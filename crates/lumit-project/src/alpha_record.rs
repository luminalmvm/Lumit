use lumit_core::model::Fingerprint;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const PRE: &str = "lumit-v1-linear-premultiplied";
pub const STRAIGHT: &str = "lumit-v1-straight";

pub fn record(path: &Path) -> Option<std::path::PathBuf> {
    if !matches!(
        path.extension()?.to_str()?.to_ascii_lowercase().as_str(),
        "png" | "tif" | "tiff" | "exr"
    ) {
        return None;
    }
    let (stem, number) = path.file_stem()?.to_str()?.rsplit_once('.')?;
    if number != "00001" {
        return None;
    }
    Some(path.with_file_name(format!(
        ".{stem}.{}.lumit-alpha",
        path.extension()?.to_str()?
    )))
}

pub fn read_record(file: &Path) -> Option<String> {
    let stat = file.symlink_metadata().ok()?;
    if !stat.is_file() || stat.len() > 128 {
        return None;
    }
    let mut text = String::new();
    std::fs::File::open(file)
        .ok()?
        .take(129)
        .read_to_string(&mut text)
        .ok()?;
    Some(text)
}

pub fn mode(text: &str, fp: &Fingerprint) -> Option<&'static str> {
    let value = text
        .strip_prefix("LumitAlpha1 ")?
        .strip_prefix(&fp.head_tail_hash)?
        .strip_prefix(' ')?;
    match value {
        PRE => Some(PRE),
        STRAIGHT => Some(STRAIGHT),
        _ => None,
    }
}

pub fn companion(first: &Path) -> Option<PathBuf> {
    let path = record(first)?;
    let text = read_record(&path)?;
    mode(&text, &crate::fingerprint_path(first).ok()?)?;
    Some(path)
}
