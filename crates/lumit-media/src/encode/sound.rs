use std::path::Path;

use super::{subtitles, AudioSettings, Encoder, Metadata, VideoSettings};
use crate::MediaError;

const RIFF_BYTES: u64 = u32::MAX as u64 - (16 << 20);

pub(super) struct Sound<'a> {
    pub(super) settings: Option<&'a AudioSettings>,
    pub(super) more: usize,
    pub(super) past_riff: bool,
}

impl<'a> Sound<'a> {
    pub(super) fn with_more(settings: Option<&'a AudioSettings>, more: usize) -> Self {
        Self {
            settings,
            more,
            past_riff: false,
        }
    }
}

impl<'a> From<Option<&'a AudioSettings>> for Sound<'a> {
    fn from(settings: Option<&'a AudioSettings>) -> Self {
        Self::with_more(settings, 0)
    }
}

impl Encoder {
    /// As [`Self::open`], with `more_sound` further audio streams after the
    /// first, each opened as `audio` says. For a file that has to carry what
    /// a recording with several audio streams carries: a comp's export is one
    /// mix and never asks. Each stream is written by its place
    /// ([`Self::write_audio_stream`]), and none is added without a first.
    pub fn open_with_sound(
        path: &Path,
        video: Option<&VideoSettings>,
        audio: Option<&AudioSettings>,
        more_sound: usize,
        metadata: &Metadata,
    ) -> Result<Self, MediaError> {
        let sound = Sound::with_more(audio, more_sound);
        subtitles::open(path, video, sound, &[], metadata)
    }

    pub fn open_sound(
        path: &Path,
        audio: &AudioSettings,
        samples: usize,
        metadata: &Metadata,
    ) -> Result<Self, MediaError> {
        let bytes = samples as u64 * audio.codec.sample_bytes();
        let sound = Sound {
            past_riff: bytes > RIFF_BYTES,
            ..Sound::from(Some(audio))
        };
        subtitles::open(path, None, sound, &[], metadata)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::encode::audio_codec::AudioCodec;

    #[test]
    fn only_a_wav_past_four_gigabytes_keeps_room_for_the_larger_header() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.wav");
        let audio = AudioSettings {
            rate: 96_000,
            bit_rate: 0,
            codec: AudioCodec::PcmF32,
            channels: 2,
        };
        for (hours, room) in [(0, false), (2, true)] {
            let samples = hours * 3600 * 96_000 * 2;
            let mut encoder =
                Encoder::open_sound(&path, &audio, samples, &Metadata::new()).unwrap();
            encoder.write_audio(&[0.5; 960]).unwrap();
            encoder.finish().unwrap();
            drop(encoder);
            let written = std::fs::read(&path).unwrap();
            let mut chunks = &written[12..];
            let mut reserved = false;
            while &chunks[..4] != b"data" {
                let size = u32::from_le_bytes(chunks[4..8].try_into().unwrap()) as usize;
                reserved |= &chunks[..4] == b"JUNK" && size >= 28;
                chunks = &chunks[8 + size.next_multiple_of(2)..];
            }
            assert_eq!(reserved, room, "{hours} h");
            let read = crate::probe::probe(&path).unwrap().audio.unwrap();
            assert_eq!(read.channels, 2);
        }
    }
}
