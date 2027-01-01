use super::format::{AudioDepth, ExportFormat, FormatCaps};
use lumit_media::encode::{audio_codec::AudioCodec, VideoCodec};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Container {
    Mp4,
    Mov,
    Mkv,
    WebM,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Sound {
    Aac,
    Pcm,
    Opus,
}

impl Container {
    pub const ALL: [Self; 4] = [Self::Mp4, Self::Mov, Self::Mkv, Self::WebM];

    pub fn usual(codec: VideoCodec) -> Self {
        match codec {
            VideoCodec::Vp9 | VideoCodec::Av1 => Self::WebM,
            VideoCodec::Ffv1 => Self::Mkv,
            c if c.intra() => Self::Mov,
            _ => Self::Mp4,
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Mov => "mov",
            Self::Mkv => "mkv",
            Self::WebM => "webm",
        }
    }

    pub fn holds(self, codec: VideoCodec) -> bool {
        match self {
            Self::Mp4 => matches!(
                codec,
                VideoCodec::H264 | VideoCodec::Hevc | VideoCodec::Av1 | VideoCodec::Mpeg2
            ),
            Self::Mov => !matches!(codec, VideoCodec::Vp9 | VideoCodec::Av1),
            Self::Mkv => !codec.any_size() && codec != VideoCodec::QtAnimation,
            Self::WebM => matches!(codec, VideoCodec::Vp9 | VideoCodec::Av1),
        }
    }

    pub fn sounds(self) -> &'static [Sound] {
        match self {
            Self::Mp4 => &[Sound::Aac],
            Self::Mov => &[Sound::Aac, Sound::Pcm],
            Self::Mkv => &[Sound::Aac, Sound::Pcm, Sound::Opus],
            Self::WebM => &[Sound::Opus],
        }
    }

    fn usual_sound(self, codec: VideoCodec) -> Sound {
        let (usual, held) = (Sound::usual(codec), self.sounds());
        match held.first() {
            Some(first) if !held.contains(&usual) => *first,
            _ => usual,
        }
    }
}

impl Sound {
    pub const ALL: [Self; 3] = [Self::Aac, Self::Pcm, Self::Opus];

    pub fn usual(codec: VideoCodec) -> Self {
        match codec {
            VideoCodec::Vp9 | VideoCodec::Av1 => Self::Opus,
            c if c.intra() => Self::Pcm,
            _ => Self::Aac,
        }
    }

    fn format(self) -> ExportFormat {
        match self {
            Self::Aac => ExportFormat::Video(VideoCodec::H264),
            Self::Pcm => ExportFormat::Video(VideoCodec::ProRes422),
            Self::Opus => ExportFormat::Video(VideoCodec::Vp9),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(try_from = "Asked")]
pub struct Pair {
    codec: VideoCodec,
    container: Container,
    sound: Sound,
}

#[derive(Deserialize)]
struct Asked {
    codec: VideoCodec,
    container: Container,
    sound: Option<Sound>,
}

impl TryFrom<Asked> for Pair {
    type Error = String;

    fn try_from(asked: Asked) -> Result<Self, String> {
        let (codec, container) = (asked.codec, asked.container);
        let sound = asked.sound.unwrap_or(container.usual_sound(codec));
        if !container.holds(codec) || !container.sounds().contains(&sound) {
            return Err(format!(
                "{} with {sound:?} sound does not fit in {container:?}",
                codec.label()
            ));
        }
        Ok(Self {
            codec,
            container,
            sound,
        })
    }
}

impl Pair {
    pub fn parts(self) -> (VideoCodec, Container, Sound) {
        (self.codec, self.container, self.sound)
    }

    pub(super) fn caps(self) -> FormatCaps {
        let sound = self.sound.format().caps();
        FormatCaps {
            audio_rates: sound.audio_rates,
            audio_depths: sound.audio_depths,
            subtitles: self.container != Container::WebM,
            ..ExportFormat::Video(self.codec).caps()
        }
    }

    pub(super) fn extension(self) -> &'static str {
        self.container.extension()
    }

    pub(super) fn audio_codec(self, depth: AudioDepth) -> AudioCodec {
        self.sound.format().audio_codec(depth)
    }
}

impl ExportFormat {
    pub fn video(codec: VideoCodec, container: Container, sound: Sound) -> Option<Self> {
        if (container, sound) == (Container::usual(codec), Sound::usual(codec)) {
            return Some(Self::Video(codec));
        }
        if cfg!(target_arch = "wasm32") {
            return None;
        }
        let asked = Asked {
            codec,
            container,
            sound: Some(sound),
        };
        Pair::try_from(asked).ok().map(Self::VideoIn)
    }

    pub fn parts(self) -> Option<(VideoCodec, Container, Sound)> {
        match self {
            Self::Video(c) => Some((c, Container::usual(c), Sound::usual(c))),
            Self::VideoIn(pair) => Some(pair.parts()),
            _ => None,
        }
    }

    pub fn video_codec(self) -> Option<VideoCodec> {
        self.parts().map(|(codec, _, _)| codec)
    }

    #[must_use]
    pub fn sound_depth(self, wanted: AudioDepth) -> AudioDepth {
        let depths = self.caps().audio_depths;
        let first = depths.first().copied().unwrap_or(wanted);
        if depths.contains(&wanted) {
            wanted
        } else {
            first
        }
    }

    #[must_use]
    pub fn in_file(self, path: &std::path::Path) -> Self {
        let Some((codec, _, sound)) = self.parts() else {
            return self;
        };
        let ending = path.extension().unwrap_or_default();
        Container::ALL
            .into_iter()
            .find(|c| ending.eq_ignore_ascii_case(c.extension()))
            .and_then(|c| {
                Self::video(codec, c, sound).or_else(|| Self::video(codec, c, c.usual_sound(codec)))
            })
            .unwrap_or(self)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;
    use lumit_media::encode::{AudioSettings, BitDepth, ColourTags, Encoder, Metadata};
    use lumit_media::encode::{VideoCodec::*, VideoSettings};
    use std::path::Path;

    #[test]
    fn every_pair_on_offer_is_written_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let (w, h, frames) = (320u32, 240u32, 12usize);
        let rgba = [200u8, 60, 40, 255].repeat((w * h) as usize);
        let mut written = 0;
        for codec in [
            H264,
            Hevc,
            Av1,
            ProRes422Proxy,
            ProRes422Lt,
            ProRes422,
            ProRes422Hq,
            ProRes4444,
            ProRes4444Xq,
            Vp9,
            QtAnimation,
            Hap,
            HapAlpha,
            HapQ,
            DnxhrLb,
            DnxhrSq,
            DnxhrHq,
            DnxhrHqx,
            Dnxhr444,
            CineForm,
            Ffv1,
            UtVideo,
            MagicYuv,
            Jpeg2000,
            Mpeg2,
            MotionJpeg,
        ] {
            for (container, sound) in Container::ALL
                .into_iter()
                .flat_map(|c| Sound::ALL.map(|s| (c, s)))
            {
                let Some(format) = ExportFormat::video(codec, container, sound) else {
                    continue;
                };
                let name = format!("{codec:?} in {container:?} with {sound:?}");
                let path = dir.path().join(&name).with_extension(format.extension());
                let languages = Vec::from_iter(format.caps().subtitles.then(|| "en".to_owned()));
                let opened = Encoder::open_with_subtitles(
                    &path,
                    Some(&VideoSettings {
                        codec,
                        width: w,
                        height: h,
                        fps_num: 60,
                        fps_den: 1,
                        bit_rate: None,
                        max_rate: None,
                        cbr: false,
                        colour: ColourTags::Srgb,
                        depth: BitDepth::Eight,
                    }),
                    Some(&AudioSettings {
                        rate: 48_000,
                        bit_rate: 128_000,
                        codec: format.audio_codec(AudioDepth::Sixteen),
                        channels: 2,
                    }),
                    &languages,
                    &Metadata::new(),
                );
                if codec.any_size() && cfg!(target_os = "macos") && opened.is_err() {
                    eprintln!("skipped: this FFmpeg cannot write {name}");
                    continue;
                }
                let mut enc = opened.unwrap_or_else(|e| panic!("{name}: {e}"));
                for n in 0..frames {
                    enc.write_rgba(&rgba).unwrap();
                    enc.write_audio(&[0.25; 800 * 2]).unwrap();
                    if n == 2 && !languages.is_empty() {
                        enc.write_subtitle(0, 20, 120, &["Hello".into()]).unwrap();
                    }
                }
                enc.finish().unwrap_or_else(|e| panic!("{name}: {e}"));

                let read = lumit_media::probe::probe(&path).unwrap();
                let (video, audio) = (read.video.unwrap(), read.audio.unwrap());
                let picture = match codec {
                    H264 => "h264",
                    Hevc => "hevc",
                    Av1 => "av1",
                    Vp9 => "vp9",
                    QtAnimation => "qtrle",
                    DnxhrLb | DnxhrSq | DnxhrHq | DnxhrHqx | Dnxhr444 => "dnxhd",
                    CineForm => "cfhd",
                    Ffv1 => "ffv1",
                    UtVideo => "utvideo",
                    MagicYuv => "magicyuv",
                    Jpeg2000 => "jpeg2000",
                    Mpeg2 => "mpeg2video",
                    MotionJpeg => "mjpeg",
                    c if c.any_size() => "hap",
                    _ => "prores",
                };
                let heard = match sound {
                    Sound::Aac => "aac",
                    Sound::Pcm => "pcm_s16le",
                    Sound::Opus => "opus",
                };
                assert_eq!((&*video.codec, &*audio.codec), (picture, heard), "{name}");
                assert_eq!((video.width, video.height), (w, h), "{name}");
                let index = lumit_media::index::build_frame_index(&path).unwrap();
                assert_eq!(index.frame_count(), frames, "{name}");
                let mut decoder =
                    lumit_media::decode::VideoDecoder::open_with(&path, index, false).unwrap();
                let last = decoder.frame_rgba(frames - 1, None).unwrap().narrowed();
                for (got, want) in last.rgba[..3].iter().zip([200u8, 60, 40]) {
                    assert!(got.abs_diff(want) <= 8, "{name}: {:?}", &last.rgba[..3]);
                }
                let heard = lumit_media::audio::decode_all(&path, 48_000).unwrap();
                assert!(heard.samples[4000].abs() > 0.1, "{name} lost its sound");
                written += 1;
            }
        }
        assert!(written >= 114, "{written}");
    }

    #[test]
    fn a_pair_no_container_holds_is_never_read() {
        let read = |json: &str| serde_json::from_str::<ExportFormat>(json);
        let mov = ExportFormat::video(H264, Container::Mov, Sound::Aac).unwrap();
        let json = serde_json::to_string(&mov).unwrap();
        assert_eq!(read(&json).unwrap(), mov);
        assert_eq!(
            read(r#"{"VideoIn":{"codec":"H264","container":"Mov"}}"#).unwrap(),
            mov
        );
        assert_eq!(
            read(r#"{"VideoIn":{"codec":"Av1","container":"Mp4"}}"#).unwrap(),
            ExportFormat::video(Av1, Container::Mp4, Sound::Aac).unwrap()
        );
        for bad in [
            r#"{"VideoIn":{"codec":"ProRes422","container":"Mp4"}}"#,
            r#"{"VideoIn":{"codec":"H264","container":"Mp4","sound":"Pcm"}}"#,
        ] {
            assert!(read(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_typed_ending_changes_the_container_and_keeps_the_codec() {
        let video = ExportFormat::Video;
        let to = |f: ExportFormat, name: &str| f.in_file(Path::new(name));
        let mov = |sound| ExportFormat::video(H264, Container::Mov, sound).unwrap();
        assert_eq!(to(video(H264), "film.MOV"), mov(Sound::Aac));
        assert_eq!(to(mov(Sound::Pcm), "film.mp4"), video(H264));
        assert_eq!(to(video(ProRes422), "film.mp4"), video(ProRes422));
        let av1 = |c, sound| ExportFormat::video(Av1, c, sound).unwrap();
        let mp4 = av1(Container::Mp4, Sound::Aac);
        assert_eq!(to(video(Av1), "film.mp4"), mp4);
        assert_eq!(to(mp4, "film.webm"), video(Av1));
        assert_eq!(to(video(Av1), "film.mov"), video(Av1));
        for name in ["film", "film.png"] {
            assert_eq!(to(mov(Sound::Pcm), name), mov(Sound::Pcm));
        }
    }
}
