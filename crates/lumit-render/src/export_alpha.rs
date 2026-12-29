use crate::export::{format::ExportFormat, AlphaMode, Channels, ExportSpec};
use lumit_media::encode::{image_alpha::ImageAlpha, Metadata, VideoCodec};
use std::path::Path;

pub(crate) fn written(spec: &ExportSpec) -> Option<ImageAlpha> {
    let says = spec.channels == Channels::RgbAlpha
        && spec.format.caps().alpha_mode
        && spec.format != ExportFormat::Video(VideoCodec::HapAlpha);
    says.then_some(match spec.alpha {
        AlphaMode::Premultiplied => ImageAlpha::Premultiplied,
        AlphaMode::Straight => ImageAlpha::Straight,
    })
}

pub(crate) fn metadata(spec: &ExportSpec) -> Metadata {
    let mut metadata = spec.metadata.clone();
    metadata.remove(ImageAlpha::TAG);
    match written(spec) {
        Some(mode) if spec.format == ExportFormat::Video(VideoCodec::Vp9) => {
            metadata.set(ImageAlpha::TAG, mode.tag());
        }
        Some(mode) => metadata.set("xmp", &mode.xmp()),
        None => {}
    }
    metadata
}

pub(crate) fn premultiplied(path: &Path) -> Option<bool> {
    let mode = match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "mov" | "webm" => lumit_media::probe::movie_alpha(path),
        "png" | "tif" | "tiff" | "exr" => lumit_media::encode::image_alpha::read(path),
        _ => None,
    };
    Some(mode? == ImageAlpha::Premultiplied)
}
