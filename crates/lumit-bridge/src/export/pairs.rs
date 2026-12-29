use super::{export_format, format_key};
use lumit_render::export::container::{Container, Pair, Sound};
use lumit_render::export::format::ExportFormat;

const SOUNDS: [(&str, Sound); 3] = [
    ("aac", Sound::Aac),
    ("pcm", Sound::Pcm),
    ("opus", Sound::Opus),
];

pub(super) fn read(key: &str) -> Option<ExportFormat> {
    let mut parts = key.split('.');
    let (codec, container, sound) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let codec = export_format(codec).ok()?.video_codec()?;
    let container = Container::ALL
        .into_iter()
        .find(|c| c.extension() == container)?;
    let (_, sound) = SOUNDS.into_iter().find(|(key, _)| *key == sound)?;
    ExportFormat::video(codec, container, sound)
}

pub(super) fn key(pair: Pair) -> String {
    let (codec, container, sound) = pair.parts();
    let codec = format_key(ExportFormat::Video(codec));
    let (sound, _) = SOUNDS
        .into_iter()
        .find(|(_, s)| *s == sound)
        .unwrap_or(SOUNDS[0]);
    format!("{codec}.{}.{sound}", container.extension())
}

pub(crate) fn settle(spec: &mut super::BridgeExportSpec, path: &std::path::Path) {
    spec.codec = in_file(&spec.codec, path);
    let depths = export_format(&spec.codec).map_or(&[][..], |f| f.caps().audio_depths);
    if !depths.iter().any(|depth| depth.bits() == spec.audio_depth) {
        spec.audio_depth = depths.first().map_or(0, |depth| depth.bits());
    }
}

pub(crate) fn in_file(codec: &str, path: &std::path::Path) -> String {
    export_format(codec).map_or_else(|_| codec.to_owned(), |f| format_key(f.in_file(path)))
}
