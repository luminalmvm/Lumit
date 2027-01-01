use super::{
    captions::SubtitleFormat, AlphaMode, ColourSpace, BUILT_IN_COLOUR_SPACES, EXPORT_AUDIO_RATES,
    UNTAGGED_COLOUR_SPACE,
};
use lumit_media::encode::{BitDepth, ImageFormat};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum AudioDepth {
    #[default]
    Sixteen,
    TwentyFour,
    Float,
}

impl AudioDepth {
    pub const ALL: [AudioDepth; 3] = [
        AudioDepth::Sixteen,
        AudioDepth::TwentyFour,
        AudioDepth::Float,
    ];

    pub fn bits(self) -> u32 {
        match self {
            AudioDepth::Sixteen => 16,
            AudioDepth::TwentyFour => 24,
            AudioDepth::Float => 32,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum AudioFormat {
    #[default]
    M4a,
    Wav,
    Mp3,
    Flac,
}

impl AudioFormat {
    pub fn label(self) -> &'static str {
        match self {
            AudioFormat::M4a => "M4A (AAC)",
            AudioFormat::Wav => "WAV (uncompressed)",
            AudioFormat::Mp3 => "MP3",
            AudioFormat::Flac => "FLAC",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            AudioFormat::M4a => "m4a",
            AudioFormat::Wav => "wav",
            AudioFormat::Mp3 => "mp3",
            AudioFormat::Flac => "flac",
        }
    }

    /// The codec this container is written with. AAC is AAC whatever depth
    /// was asked for — it stores no samples to give a width to — so the depth
    /// only picks between the PCM widths, and a depth AAC cannot honour
    /// is refused by [`ExportSpec::check`] long before this is called.
    pub fn codec(self, depth: AudioDepth) -> lumit_media::encode::audio_codec::AudioCodec {
        match (self, depth) {
            (AudioFormat::M4a, _) => lumit_media::encode::audio_codec::AudioCodec::Aac,
            (AudioFormat::Mp3, _) => lumit_media::encode::audio_codec::AudioCodec::Mp3,
            (AudioFormat::Flac, AudioDepth::Sixteen) => {
                lumit_media::encode::audio_codec::AudioCodec::FlacS16
            }
            (AudioFormat::Flac, _) => lumit_media::encode::audio_codec::AudioCodec::FlacS24,
            (AudioFormat::Wav, AudioDepth::Sixteen) => {
                lumit_media::encode::audio_codec::AudioCodec::PcmS16
            }
            (AudioFormat::Wav, AudioDepth::TwentyFour) => {
                lumit_media::encode::audio_codec::AudioCodec::PcmS24
            }
            (AudioFormat::Wav, AudioDepth::Float) => {
                lumit_media::encode::audio_codec::AudioCodec::PcmF32
            }
        }
    }
}

/// The loudness an export is made to: a first run measures the mix, the
/// master moves by the difference, and the limiter holds the true peak.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ExportLoudness {
    /// Integrated loudness, in LUFS.
    pub lufs: f64,
    /// The highest true peak, in dBTP.
    pub true_peak_db: f64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum ExportFormat {
    Video(lumit_media::encode::VideoCodec),
    VideoIn(super::container::Pair),
    /// A numbered image per frame — `shot.00001.png` beside the chosen path.
    Images(lumit_media::encode::ImageFormat),
    Still(lumit_media::encode::ImageFormat),
    Audio(AudioFormat),
    Stems(AudioFormat),
    Captions(SubtitleFormat),
    Gif,
    /// An animated `.webp`, lossy unless asked otherwise.
    Webp {
        lossless: bool,
    },
}

/// What one output format can and cannot carry (docs/06 §7.4).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FormatCaps {
    pub video: bool,
    pub audio: bool,
    pub alpha: bool,
    /// The choice between premultiplied and straight alpha means something.
    /// A GIF's alpha is on or off, so its kept pixels are always straight.
    pub alpha_mode: bool,
    pub gif: bool,
    /// The colour depths this format can write, best last.
    pub depths: &'static [lumit_media::encode::BitDepth],
    /// The sample rates this format's audio stream can be written at, empty
    /// where it carries no sound at all.
    pub audio_rates: &'static [u32],
    /// The sample widths this format's audio stream can be written at, empty
    /// where it carries no sound at all.
    ///
    /// AAC lists **sixteen only**: a lossy transform codec stores coefficients
    /// rather than samples, so it has no sample width to set.
    pub audio_depths: &'static [AudioDepth],
    /// A video bitrate applies (lossless formats have none to choose).
    pub bit_rate: bool,
    pub metadata: bool,
    /// The colour spaces this format's container can *state* — the nclx/`colr`
    /// box on an mp4, the cICP chunk on a PNG. A space the file cannot name is
    /// refused rather than written unlabelled, because a wide-gamut file that
    /// says nothing is read as sRGB and comes back looking wrong. Empty where
    /// the format carries no picture at all.
    pub colour_spaces: &'static [ColourSpace],
    /// The fastest the file plays, frames a second, or `None` for no limit.
    /// Browsers hold a frame of a hundredth of a second or less for ten, and a
    /// GIF counts in hundredths, so it goes no faster than 50, two a frame.
    pub max_fps: Option<u32>,
    pub subtitles: bool,
    pub any_size: bool,
}

/// Eight bits only: H.264 and HEVC are written 4:2:0 at eight bits.
const EIGHT_ONLY: &[BitDepth] = &[BitDepth::Eight];
/// The still formats and ProRes take either width. Sixteen fills a ProRes
/// file's ten bits from the deeper composite.
const EIGHT_OR_SIXTEEN: &[BitDepth] = &[BitDepth::Eight, BitDepth::Sixteen];
/// OpenEXR carries floats and nothing else — writing eight-bit codes into one
/// would be a scene file holding a picture, which is the one thing the format
/// is for not doing. Half first because it is what a render farm writes.
const EXR_DEPTHS: &[BitDepth] = &[BitDepth::Half, BitDepth::Float];
/// AAC has no sample width of its own; only the delivery default stands.
const AAC_DEPTH: &[AudioDepth] = &[AudioDepth::Sixteen];
/// Opus runs at 48 kHz, the one rate the export offers it.
const OPUS_RATES: &[u32] = &[48_000];
const MP3_RATES: &[u32] = &[44_100, 48_000];
const PCM_DEPTHS: &[AudioDepth] = &[AudioDepth::Sixteen, AudioDepth::TwentyFour];
const WAV_DEPTHS: &[AudioDepth] = &AudioDepth::ALL;
/// What a still sequence can state. PNG carries cICP and TIFF carries nothing,
/// and one export writes one kind of file, so the honest common answer is the
/// space that needs no tag; `a_format_refuses_a_colour_space_it_cannot_state`
/// keeps this row and the exporter in step.
const STILL_COLOUR_SPACES: &[ColourSpace] = UNTAGGED_COLOUR_SPACE;

impl ExportFormat {
    #[must_use]
    pub fn resumable(self) -> bool {
        matches!(self, Self::Video(_) | Self::VideoIn(_) | Self::Images(_))
    }

    pub fn caps(self) -> FormatCaps {
        match self {
            ExportFormat::VideoIn(pair) => pair.caps(),
            ExportFormat::Video(lumit_media::encode::VideoCodec::Vp9) => FormatCaps {
                video: true,
                audio: true,
                alpha: true,
                alpha_mode: true,
                gif: false,
                depths: EIGHT_ONLY,
                audio_rates: OPUS_RATES,
                audio_depths: AAC_DEPTH,
                bit_rate: true,
                metadata: true,
                colour_spaces: BUILT_IN_COLOUR_SPACES,
                max_fps: None,
                subtitles: false,
                any_size: false,
            },
            ExportFormat::Video(lumit_media::encode::VideoCodec::Av1) => FormatCaps {
                alpha: false,
                alpha_mode: false,
                depths: EIGHT_OR_SIXTEEN,
                ..ExportFormat::Video(lumit_media::encode::VideoCodec::Vp9).caps()
            },
            ExportFormat::Video(c) if c.intra() => FormatCaps {
                video: true,
                audio: true,
                alpha: c.has_alpha(),
                alpha_mode: c.has_alpha(),
                gif: false,
                depths: if c.deep() {
                    EIGHT_OR_SIXTEEN
                } else {
                    EIGHT_ONLY
                },
                audio_rates: EXPORT_AUDIO_RATES,
                audio_depths: PCM_DEPTHS,
                bit_rate: false,
                metadata: true,
                colour_spaces: BUILT_IN_COLOUR_SPACES,
                max_fps: None,
                subtitles: true,
                any_size: c.any_size(),
            },
            ExportFormat::Video(lumit_media::encode::VideoCodec::Mpeg2) => FormatCaps {
                max_fps: Some(60),
                ..ExportFormat::Video(lumit_media::encode::VideoCodec::H264).caps()
            },
            ExportFormat::Video(_) => FormatCaps {
                video: true,
                audio: true,
                alpha: false,
                alpha_mode: false,
                gif: false,
                depths: EIGHT_ONLY,
                audio_rates: EXPORT_AUDIO_RATES,
                audio_depths: AAC_DEPTH,
                bit_rate: true,
                metadata: true,
                colour_spaces: BUILT_IN_COLOUR_SPACES,
                max_fps: None,
                subtitles: true,
                any_size: false,
            },
            // Stills: lossless RGBA, either depth, no sound and no bitrate.
            // The image2 muxer writes one file per frame and has nowhere to
            // put container metadata.
            ExportFormat::Images(f) | ExportFormat::Still(f) => FormatCaps {
                video: true,
                audio: false,
                alpha: true,
                alpha_mode: true,
                gif: false,
                depths: if f == lumit_media::encode::ImageFormat::Exr {
                    EXR_DEPTHS
                } else {
                    EIGHT_OR_SIXTEEN
                },
                audio_rates: &[],
                audio_depths: &[],
                bit_rate: false,
                metadata: false,
                colour_spaces: STILL_COLOUR_SPACES,
                max_fps: None,
                subtitles: false,
                any_size: true,
            },
            // A GIF is eight-bit sRGB with no sound, no bitrate and no tags.
            // Its alpha is one bit, but it is still alpha.
            ExportFormat::Gif => FormatCaps {
                video: true,
                audio: false,
                alpha: true,
                alpha_mode: false,
                gif: true,
                depths: EIGHT_ONLY,
                audio_rates: &[],
                audio_depths: &[],
                bit_rate: false,
                metadata: false,
                colour_spaces: UNTAGGED_COLOUR_SPACE,
                max_fps: Some(50),
                subtitles: false,
                any_size: true,
            },
            ExportFormat::Webp { .. } => FormatCaps {
                gif: false,
                max_fps: Some(60),
                ..ExportFormat::Gif.caps()
            },
            ExportFormat::Captions(_) => FormatCaps {
                audio: false,
                audio_rates: &[],
                audio_depths: &[],
                bit_rate: false,
                metadata: false,
                ..ExportFormat::Audio(AudioFormat::Wav).caps()
            },
            ExportFormat::Audio(f) | ExportFormat::Stems(f) => FormatCaps {
                video: false,
                audio: true,
                alpha: false,
                alpha_mode: false,
                gif: false,
                depths: &[],
                audio_rates: match f {
                    AudioFormat::Mp3 => MP3_RATES,
                    _ => EXPORT_AUDIO_RATES,
                },
                audio_depths: match f {
                    AudioFormat::M4a | AudioFormat::Mp3 => AAC_DEPTH,
                    AudioFormat::Wav => WAV_DEPTHS,
                    AudioFormat::Flac => PCM_DEPTHS,
                },
                bit_rate: f.codec(AudioDepth::Sixteen).has_bit_rate(),
                metadata: true,
                colour_spaces: &[],
                max_fps: None,
                subtitles: false,
                any_size: false,
            },
        }
    }

    pub fn in_this_build(self) -> bool {
        #[cfg(target_arch = "wasm32")]
        return true;
        #[cfg(not(target_arch = "wasm32"))]
        match self {
            ExportFormat::Video(codec) => codec.in_this_build(),
            ExportFormat::VideoIn(pair) => pair.parts().0.in_this_build(),
            ExportFormat::Webp { .. } => lumit_media::encode::webp::in_this_build(),
            ExportFormat::Audio(f) | ExportFormat::Stems(f) => {
                f.codec(AudioDepth::Sixteen).in_this_build()
            }
            _ => true,
        }
    }

    pub fn usual_alpha(self) -> AlphaMode {
        match self {
            ExportFormat::Images(ImageFormat::Exr) | ExportFormat::Still(ImageFormat::Exr) => {
                AlphaMode::Premultiplied
            }
            _ => AlphaMode::Straight,
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            ExportFormat::Video(c) => c.extension(),
            ExportFormat::VideoIn(pair) => pair.extension(),
            ExportFormat::Images(f) | ExportFormat::Still(f) => f.extension(),
            ExportFormat::Audio(f) | ExportFormat::Stems(f) => f.extension(),
            ExportFormat::Captions(f) => f.extension(),
            ExportFormat::Gif => "gif",
            ExportFormat::Webp { .. } => "webp",
        }
    }

    /// The codec this format's sound is written with: PCM beside ProRes, as
    /// an editor expects of a master, and AAC beside H.264 and HEVC.
    pub fn audio_codec(self, depth: AudioDepth) -> lumit_media::encode::audio_codec::AudioCodec {
        match self {
            ExportFormat::VideoIn(pair) => pair.audio_codec(depth),
            ExportFormat::Video(
                lumit_media::encode::VideoCodec::Vp9 | lumit_media::encode::VideoCodec::Av1,
            ) => lumit_media::encode::audio_codec::AudioCodec::Opus,
            ExportFormat::Video(c) if c.intra() => AudioFormat::Wav.codec(depth),
            ExportFormat::Audio(f) | ExportFormat::Stems(f) => f.codec(depth),
            _ => lumit_media::encode::audio_codec::AudioCodec::Aac,
        }
    }
}

pub(super) fn sound_rate(spec: &super::ExportSpec) -> f64 {
    let depths = spec.format.caps().audio_depths;
    match depths.len() {
        _ if !spec.include_audio => 0.0,
        0 => 0.0,
        1 => spec.audio_bit_rate as f64,
        _ => {
            let sample = spec.audio_depth.bits() * u32::from(spec.audio_layout.channels());
            f64::from(spec.audio_rate) * f64::from(sample)
        }
    }
}
