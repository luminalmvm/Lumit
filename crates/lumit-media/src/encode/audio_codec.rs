#[cfg(not(target_arch = "wasm32"))]
use rsmpeg::ffi;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum AudioCodec {
    #[default]
    Aac,
    PcmS16,
    PcmS24,
    PcmF32,
    Opus,
    Mp3,
    FlacS16,
    FlacS24,
}

impl AudioCodec {
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn codec_id(self) -> ffi::AVCodecID {
        match self {
            AudioCodec::Aac => ffi::AV_CODEC_ID_AAC,
            AudioCodec::PcmS16 => ffi::AV_CODEC_ID_PCM_S16LE,
            AudioCodec::PcmS24 => ffi::AV_CODEC_ID_PCM_S24LE,
            AudioCodec::PcmF32 => ffi::AV_CODEC_ID_PCM_F32LE,
            AudioCodec::Opus => ffi::AV_CODEC_ID_OPUS,
            AudioCodec::Mp3 => ffi::AV_CODEC_ID_MP3,
            AudioCodec::FlacS16 | AudioCodec::FlacS24 => ffi::AV_CODEC_ID_FLAC,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn sample_fmt(self) -> i32 {
        match self {
            AudioCodec::Aac | AudioCodec::Mp3 => ffi::AV_SAMPLE_FMT_FLTP,
            AudioCodec::PcmS16 | AudioCodec::FlacS16 => ffi::AV_SAMPLE_FMT_S16,
            AudioCodec::PcmS24 | AudioCodec::FlacS24 => ffi::AV_SAMPLE_FMT_S32,
            AudioCodec::PcmF32 | AudioCodec::Opus => ffi::AV_SAMPLE_FMT_FLT,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn within_reach(self, bit_rate: i64, channels: i32) -> i64 {
        const OPUS_MOST: i64 = 256_000;
        const MP3_MOST: i64 = 320_000;
        match self {
            AudioCodec::Opus => bit_rate.min(OPUS_MOST * i64::from(channels.max(1))),
            AudioCodec::Mp3 => bit_rate.min(MP3_MOST),
            _ => bit_rate,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn sample_bytes(self) -> u64 {
        match self {
            AudioCodec::PcmS16 => 2,
            AudioCodec::PcmS24 => 3,
            AudioCodec::PcmF32 => 4,
            AudioCodec::Aac
            | AudioCodec::Opus
            | AudioCodec::Mp3
            | AudioCodec::FlacS16
            | AudioCodec::FlacS24 => 0,
        }
    }

    pub fn has_bit_rate(self) -> bool {
        matches!(self, AudioCodec::Aac | AudioCodec::Opus | AudioCodec::Mp3)
    }

    pub fn in_this_build(self) -> bool {
        #[cfg(target_arch = "wasm32")]
        return true;
        #[cfg(not(target_arch = "wasm32"))]
        rsmpeg::avcodec::AVCodec::find_encoder(self.codec_id()).is_some()
    }

    pub fn is_pcm(self) -> bool {
        matches!(
            self,
            AudioCodec::PcmS16 | AudioCodec::PcmS24 | AudioCodec::PcmF32
        )
    }

    pub fn label(self) -> &'static str {
        match self {
            AudioCodec::Aac => "AAC",
            AudioCodec::PcmS16 => "PCM 16-bit",
            AudioCodec::PcmS24 => "PCM 24-bit",
            AudioCodec::PcmF32 => "PCM 32-bit float",
            AudioCodec::Opus => "Opus",
            AudioCodec::Mp3 => "MP3",
            AudioCodec::FlacS16 => "FLAC 16-bit",
            AudioCodec::FlacS24 => "FLAC 24-bit",
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::super::{AudioSettings, Encoder, Metadata};
    use super::AudioCodec;

    #[test]
    fn opus_opens_at_every_bitrate_the_export_window_takes() {
        let dir = tempfile::tempdir().unwrap();
        for (channels, bit_rate) in [(1, 320_000), (2, 320_000), (2, 640_000)] {
            let sound = AudioSettings {
                rate: 48_000,
                bit_rate,
                codec: AudioCodec::Opus,
                channels,
            };
            let path = dir.path().join(format!("{channels}-{bit_rate}.webm"));
            let mut enc = Encoder::open(&path, None, Some(&sound), &Metadata::new()).unwrap();
            enc.write_audio(&vec![0.1; 48_000 * usize::from(channels)])
                .unwrap();
            enc.finish().unwrap();
            let read = crate::probe::probe(&path).unwrap().audio.unwrap();
            assert_eq!(read.channels, i32::from(channels));
        }
    }
}
