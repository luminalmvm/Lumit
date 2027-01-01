use super::pairs;
use lumit_media::encode::{ImageFormat, VideoCodec};
use lumit_render::export::captions::SubtitleFormat;
use lumit_render::export::format::{AudioFormat, ExportFormat};

pub(super) fn export_format(codec: &str) -> Result<ExportFormat, String> {
    Ok(match codec {
        "h264" => ExportFormat::Video(VideoCodec::H264),
        #[cfg(target_arch = "wasm32")]
        "vp9" | "av1" => ExportFormat::Video(VideoCodec::H264),
        #[cfg(not(target_arch = "wasm32"))]
        "vp9" => ExportFormat::Video(VideoCodec::Vp9),
        #[cfg(not(target_arch = "wasm32"))]
        "av1" => ExportFormat::Video(VideoCodec::Av1),
        #[cfg(not(target_arch = "wasm32"))]
        "qtrle" => ExportFormat::Video(VideoCodec::QtAnimation),
        #[cfg(not(target_arch = "wasm32"))]
        "hap" => ExportFormat::Video(VideoCodec::Hap),
        #[cfg(not(target_arch = "wasm32"))]
        "hap_alpha" => ExportFormat::Video(VideoCodec::HapAlpha),
        #[cfg(not(target_arch = "wasm32"))]
        "hap_q" => ExportFormat::Video(VideoCodec::HapQ),
        "hevc" => ExportFormat::Video(VideoCodec::Hevc),
        "prores_proxy" => ExportFormat::Video(VideoCodec::ProRes422Proxy),
        "prores_lt" => ExportFormat::Video(VideoCodec::ProRes422Lt),
        "prores_422" => ExportFormat::Video(VideoCodec::ProRes422),
        "prores_hq" => ExportFormat::Video(VideoCodec::ProRes422Hq),
        "prores_4444" => ExportFormat::Video(VideoCodec::ProRes4444),
        "prores_4444xq" => ExportFormat::Video(VideoCodec::ProRes4444Xq),
        "png" => ExportFormat::Images(ImageFormat::Png),
        "tiff" => ExportFormat::Images(ImageFormat::Tiff),
        "exr" => ExportFormat::Images(ImageFormat::Exr),
        "png_still" => ExportFormat::Still(ImageFormat::Png),
        "tiff_still" => ExportFormat::Still(ImageFormat::Tiff),
        "exr_still" => ExportFormat::Still(ImageFormat::Exr),
        "m4a_stems" => ExportFormat::Stems(AudioFormat::M4a),
        "wav_stems" => ExportFormat::Stems(AudioFormat::Wav),
        "srt" => ExportFormat::Captions(SubtitleFormat::Srt),
        "vtt" => ExportFormat::Captions(SubtitleFormat::Vtt),
        "m4a" => ExportFormat::Audio(AudioFormat::M4a),
        "wav" => ExportFormat::Audio(AudioFormat::Wav),
        "gif" => ExportFormat::Gif,
        "webp" => ExportFormat::Webp { lossless: false },
        "webp_lossless" => ExportFormat::Webp { lossless: true },
        other => pairs::read(other).ok_or_else(|| format!("export: unknown format '{other}'"))?,
    })
}

pub(super) fn format_key(format: ExportFormat) -> String {
    let key = match format {
        ExportFormat::Video(VideoCodec::H264) => "h264",
        ExportFormat::Video(VideoCodec::Hevc) => "hevc",
        ExportFormat::Video(VideoCodec::ProRes422Proxy) => "prores_proxy",
        ExportFormat::Video(VideoCodec::ProRes422Lt) => "prores_lt",
        ExportFormat::Video(VideoCodec::ProRes422) => "prores_422",
        ExportFormat::Video(VideoCodec::ProRes422Hq) => "prores_hq",
        ExportFormat::Video(VideoCodec::ProRes4444) => "prores_4444",
        ExportFormat::Video(VideoCodec::ProRes4444Xq) => "prores_4444xq",
        ExportFormat::Video(VideoCodec::Vp9) => "vp9",
        ExportFormat::Video(VideoCodec::Av1) => "av1",
        ExportFormat::Video(VideoCodec::QtAnimation) => "qtrle",
        ExportFormat::Video(VideoCodec::Hap) => "hap",
        ExportFormat::Video(VideoCodec::HapAlpha) => "hap_alpha",
        ExportFormat::Video(VideoCodec::HapQ) => "hap_q",
        ExportFormat::Images(ImageFormat::Png) => "png",
        ExportFormat::Images(ImageFormat::Tiff) => "tiff",
        ExportFormat::Images(ImageFormat::Exr) => "exr",
        ExportFormat::Still(ImageFormat::Png) => "png_still",
        ExportFormat::Still(ImageFormat::Tiff) => "tiff_still",
        ExportFormat::Still(ImageFormat::Exr) => "exr_still",
        ExportFormat::Stems(AudioFormat::M4a) => "m4a_stems",
        ExportFormat::Stems(AudioFormat::Wav) => "wav_stems",
        ExportFormat::Captions(SubtitleFormat::Srt) => "srt",
        ExportFormat::Captions(SubtitleFormat::Vtt) => "vtt",
        ExportFormat::Audio(AudioFormat::M4a) => "m4a",
        ExportFormat::Audio(AudioFormat::Wav) => "wav",
        ExportFormat::Gif => "gif",
        ExportFormat::Webp { lossless: false } => "webp",
        ExportFormat::Webp { lossless: true } => "webp_lossless",
        ExportFormat::VideoIn(pair) => return pairs::key(pair),
    };
    key.to_owned()
}
