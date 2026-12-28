use crate::export::{format::ExportFormat, AlphaMode, Channels, ExportSpec};
use lumit_core::model::FootageItem;
use lumit_media::encode::{sequence_frame_path, Metadata};
use std::io::{Read, Write};
use std::path::Path;

const PRE: &str = "lumit-v1-linear-premultiplied";
const STRAIGHT: &str = "lumit-v1-straight";
const ORIGIN: &str = "lumit_linear_alpha";

fn tag(spec: &ExportSpec) -> Option<&'static str> {
    (spec.channels == Channels::RgbAlpha && spec.format.caps().alpha_mode).then_some(
        match spec.alpha {
            AlphaMode::Premultiplied => PRE,
            AlphaMode::Straight => STRAIGHT,
        },
    )
}

pub(crate) fn metadata(spec: &ExportSpec) -> Metadata {
    let mut metadata = spec.metadata.clone();
    metadata.remove(lumit_media::encode::ALPHA_TAG);
    if let Some(mode) = tag(spec) {
        metadata.set(lumit_media::encode::ALPHA_TAG, mode);
    }
    metadata
}

fn record(path: &Path) -> Option<std::path::PathBuf> {
    let (stem, number) = path.file_stem()?.to_str()?.rsplit_once('.')?;
    if number != "00001" {
        return None;
    }
    Some(path.with_file_name(format!(
        ".{stem}.{}.lumit-alpha",
        path.extension()?.to_str()?
    )))
}

pub(crate) fn save_sequence(path: &Path, spec: &ExportSpec) -> Option<()> {
    if !matches!(spec.format, ExportFormat::Images(_)) {
        return None;
    }
    let first = sequence_frame_path(path, 1);
    let file = record(&first)?;
    let mode = tag(spec).unwrap_or("opaque");
    if mode == "opaque" && !file.exists() {
        return None;
    }
    let fp = lumit_project::fingerprint_path(&first).ok()?;
    let text = format!("LumitAlpha1 {} {}", fp.head_tail_hash, mode);
    if file.exists() && !read_record(&file)?.starts_with("LumitAlpha1 ") {
        return None;
    }
    let temp = file.with_extension(uuid::Uuid::now_v7().to_string());
    let mut output = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temp)
        .ok()?;
    let result = output.write_all(text.as_bytes());
    drop(output);
    if result.and_then(|_| std::fs::rename(&temp, &file)).is_err() {
        let _ = std::fs::remove_file(temp);
        return None;
    }
    Some(())
}

fn read_record(file: &Path) -> Option<String> {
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

pub(crate) fn detected(
    path: &Path,
    fp: Option<&lumit_core::model::Fingerprint>,
) -> Option<AlphaMode> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    let value = match ext.as_str() {
        "mov" | "webm" => lumit_media::probe::export_alpha_tag(path)?,
        "png" | "tif" | "tiff" | "exr" => {
            let text = read_record(&record(path)?)?;
            let prefix = format!("LumitAlpha1 {} ", fp?.head_tail_hash);
            text.strip_prefix(&prefix)?.to_owned()
        }
        _ => return None,
    };
    match value.as_str() {
        PRE => Some(AlphaMode::Premultiplied),
        STRAIGHT => Some(AlphaMode::Straight),
        _ => None,
    }
}

pub fn on_import(item: &mut FootageItem) {
    let path = Path::new(&item.media.absolute_path);
    if detected(path, item.media.fingerprint.as_ref()) == Some(AlphaMode::Premultiplied) {
        item.interpretation.alpha =
            lumit_core::interpretation::AlphaMode::Premultiplied { matte: [0; 3] };
        item.media.extra.insert(ORIGIN.into(), true.into());
    }
}

pub(crate) fn associated(item: &FootageItem) -> bool {
    item.media.extra.get(ORIGIN).and_then(|v| v.as_bool()) == Some(true)
}
