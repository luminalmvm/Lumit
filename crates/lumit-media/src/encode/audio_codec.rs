#[cfg(not(target_arch = "wasm32"))]
use rsmpeg::ffi;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum AudioCodec {
    #[default]
    Aac,
    PcmS16,
    PcmS24,
    Opus,
}

impl AudioCodec {
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn codec_id(self) -> ffi::AVCodecID {
        match self {
            AudioCodec::Aac => ffi::AV_CODEC_ID_AAC,
            AudioCodec::PcmS16 => ffi::AV_CODEC_ID_PCM_S16LE,
            AudioCodec::PcmS24 => ffi::AV_CODEC_ID_PCM_S24LE,
            AudioCodec::Opus => ffi::AV_CODEC_ID_OPUS,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn sample_fmt(self) -> i32 {
        match self {
            AudioCodec::Aac => ffi::AV_SAMPLE_FMT_FLTP,
            AudioCodec::PcmS16 => ffi::AV_SAMPLE_FMT_S16,
            AudioCodec::PcmS24 => ffi::AV_SAMPLE_FMT_S32,
            AudioCodec::Opus => ffi::AV_SAMPLE_FMT_FLT,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            AudioCodec::Aac => "AAC",
            AudioCodec::PcmS16 => "PCM 16-bit",
            AudioCodec::PcmS24 => "PCM 24-bit",
            AudioCodec::Opus => "Opus",
        }
    }
}
