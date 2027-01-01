use crate::export::{AlphaMode, Channels, ExportSpec};
use lumit_media::encode::{image_alpha::ImageAlpha, Metadata};
use std::path::Path;

pub(crate) fn written(spec: &ExportSpec) -> Option<ImageAlpha> {
    let says = spec.channels == Channels::RgbAlpha && spec.format.caps().alpha_mode;
    says.then_some(match spec.alpha {
        AlphaMode::Premultiplied => ImageAlpha::Premultiplied,
        AlphaMode::Straight => ImageAlpha::Straight,
    })
}

pub(crate) fn metadata(spec: &ExportSpec) -> Metadata {
    let mut metadata = spec.metadata.clone();
    metadata.remove(ImageAlpha::TAG);
    match written(spec) {
        Some(mode) if matches!(spec.format.extension(), "webm" | "mkv") => {
            metadata.set(ImageAlpha::TAG, mode.tag());
        }
        Some(mode) => metadata.set("xmp", &mode.xmp()),
        None => {}
    }
    metadata
}

pub(crate) fn premultiplied(path: &Path) -> Option<bool> {
    if !lumit_core::connections::permits(path) {
        return None;
    }
    let mode = match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "mov" | "webm" | "mkv" => lumit_media::probe::movie_alpha(path),
        "png" | "tif" | "tiff" | "exr" => lumit_media::encode::image_alpha::read(path),
        _ => None,
    };
    Some(mode? == ImageAlpha::Premultiplied)
}
