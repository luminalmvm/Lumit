use super::NamedPreset;
use crate::export::format::{AudioDepth, AudioFormat, ExportFormat};
use crate::export::{Bitrate, ExportSpec};
use lumit_media::encode::{BitDepth, VideoCodec};
use serde_json::Value;

const WHOLE: &str = "whole";

pub(super) fn write(preset: &NamedPreset) -> serde_json::Result<Value> {
    let plain = for_0_12_1(&preset.spec);
    let mut value = serde_json::to_value(preset)?;
    if plain != preset.spec {
        let whole = std::mem::replace(&mut value["spec"], serde_json::to_value(plain)?);
        value[WHOLE] = whole;
    }
    Ok(value)
}

pub(super) fn read(mut value: Value) -> serde_json::Result<NamedPreset> {
    if let Some(whole) = value.get_mut(WHOLE).map(Value::take) {
        value["spec"] = whole;
    }
    serde_json::from_value(value)
}

fn for_0_12_1(spec: &ExportSpec) -> ExportSpec {
    let mut plain = spec.clone();
    plain.format = plain_format(spec.format);
    plain.stems |= matches!(spec.format, ExportFormat::Stems(_));
    if plain.format != spec.format && !plain.format.caps().depths.contains(&spec.depth) {
        plain.depth = BitDepth::Eight;
    }
    if matches!(spec.bitrate, Bitrate::MaxSize { .. }) {
        plain.bitrate = Bitrate::Auto;
    }
    if matches!(spec.audio_depth, AudioDepth::Float) {
        plain.audio_depth = AudioDepth::TwentyFour;
    }
    for also in &mut plain.also {
        also.format = plain_format(also.format);
        also.own = None;
    }
    plain
}

fn plain_format(format: ExportFormat) -> ExportFormat {
    match format {
        ExportFormat::Video(codec) => ExportFormat::Video(plain_codec(codec)),
        ExportFormat::VideoIn(pair) => ExportFormat::Video(plain_codec(pair.parts().0)),
        ExportFormat::Still(image) => ExportFormat::Images(image),
        ExportFormat::Stems(sound) | ExportFormat::Audio(sound) => {
            ExportFormat::Audio(plain_sound(sound))
        }
        ExportFormat::Captions(_) => ExportSpec::default().format,
        ExportFormat::Images(_) | ExportFormat::Gif | ExportFormat::Webp { .. } => format,
    }
}

fn plain_codec(codec: VideoCodec) -> VideoCodec {
    match codec {
        VideoCodec::Av1 => VideoCodec::Hevc,
        VideoCodec::Mpeg2 => VideoCodec::H264,
        VideoCodec::H264
        | VideoCodec::Hevc
        | VideoCodec::Vp9
        | VideoCodec::QtAnimation
        | VideoCodec::ProRes422Proxy
        | VideoCodec::ProRes422Lt
        | VideoCodec::ProRes422
        | VideoCodec::ProRes422Hq
        | VideoCodec::ProRes4444
        | VideoCodec::ProRes4444Xq => codec,
        codec if codec.has_alpha() => VideoCodec::ProRes4444,
        _ => VideoCodec::ProRes422Hq,
    }
}

fn plain_sound(sound: AudioFormat) -> AudioFormat {
    match sound {
        AudioFormat::Mp3 => AudioFormat::M4a,
        AudioFormat::Flac => AudioFormat::Wav,
        AudioFormat::M4a | AudioFormat::Wav => sound,
    }
}
