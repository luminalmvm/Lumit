//! Named export presets, saved between sessions (docs/07 §11).
//!
//! # In plain terms
//!
//! An export has a lot of settings, and most of the time a person exports the
//! same way twice. A **preset** is that whole set of settings under a name:
//! pick it and every field fills in at once.
//!
//! Two kinds live side by side. **Built-ins** ship with Lumit (docs/06 §7.5)
//! and are read-only. **User presets** are saved from the dialog and live
//! in one small JSON file in the application's data directory, so they follow
//! the user between projects. A user preset with a built-in's name is the one
//! used, and a name Lumit no longer offers still answers.
//!
//! The file is a convenience, never a correctness matter: a missing or damaged
//! one reads as an empty library rather than an error, because losing your
//! saved presets should cost you a re-save, not an export.

use crate::export::format::{AudioDepth, AudioFormat, ExportFormat, ExportLoudness};
use crate::export::{Bitrate, Channels, ExportSpec};
use crate::held_file::HeldFile;
use lumit_core::model::Composition;
use lumit_core::pixels::Resample;
use lumit_media::encode::{BitDepth, ImageFormat, VideoCodec};
use std::path::{Path, PathBuf};

mod older;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct NamedPreset {
    pub name: String,
    pub spec: ExportSpec,
}

/// Where the user's own presets are kept. `None` only when the platform has
/// no home directory, in which case the library is in memory for the session
/// and nothing is written — the same answer every other store here gives.
pub fn default_path() -> Option<PathBuf> {
    lumit_project::export_presets_path()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Own,
    Older,
    Edit,
    Post,
    Live,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub name: String,
    pub group: Group,
    pub note: &'static str,
    pub size: Option<(u32, u32)>,
}

#[derive(Clone, Copy)]
enum Frame {
    Comp,
    Within(u32, u32),
    /// Enlarges as well as shrinks, and turns with a tall composition.
    Enlarged(u32, u32),
    Exactly(u32, u32),
}

impl Frame {
    fn of(self, w: u32, h: u32) -> (u32, u32) {
        let fit = |box_w: u32, box_h: u32, most: f64| {
            let (fw, fh) = (f64::from(w.max(1)), f64::from(h.max(1)));
            let scale = (f64::from(box_w) / fw).min(f64::from(box_h) / fh);
            if scale >= most {
                return (w, h);
            }
            let even = |side: f64| ((side * scale / 2.0).round() as u32 * 2).max(2);
            (even(fw), even(fh))
        };
        match self {
            Frame::Comp => (w, h),
            Frame::Within(box_w, box_h) => fit(box_w, box_h, 1.0),
            Frame::Enlarged(long, short) if h > w => fit(short, long, f64::INFINITY),
            Frame::Enlarged(long, short) => fit(long, short, f64::INFINITY),
            Frame::Exactly(w, h) => (w, h),
        }
    }
}

struct BuiltIn {
    name: &'static str,
    group: Group,
    note: &'static str,
    frame: Frame,
    most_fps: Option<f64>,
    spec: ExportSpec,
}

impl BuiltIn {
    fn spec_for(self, comp: Option<&Composition>) -> ExportSpec {
        let Some(comp) = comp else {
            return self.spec;
        };
        let own = (comp.width, comp.height);
        ExportSpec {
            target: Some(self.frame.of(own.0, own.1)).filter(|size| *size != own),
            fps: self.most_fps.filter(|most| comp.frame_rate.fps() > *most),
            loudness: comp.loudness_target.map(|t| ExportLoudness {
                lufs: t.lufs,
                true_peak_db: t.true_peak_db,
            }),
            ..self.spec
        }
    }

    fn size(&self, comp: Option<&Composition>) -> Option<(u32, u32)> {
        match (self.group, self.frame, comp) {
            (Group::Post, Frame::Exactly(w, h), _) => Some((w, h)),
            (Group::Post, frame, Some(comp)) => Some(frame.of(comp.width, comp.height)),
            _ => None,
        }
    }
}

fn built_ins() -> Vec<BuiltIn> {
    let plain = |format: ExportFormat| ExportSpec {
        format,
        alpha: format.usual_alpha(),
        resample: Resample::High,
        ..ExportSpec::default()
    };
    let clear = |format| ExportSpec {
        channels: Channels::RgbAlpha,
        ..plain(format)
    };
    let older = |name, codec, frame, most_fps, bitrate| BuiltIn {
        name,
        group: Group::Older,
        note: "",
        frame,
        most_fps,
        spec: ExportSpec {
            bitrate,
            ..plain(ExportFormat::Video(codec))
        },
    };
    let mbps = |target: i64, peak: i64| Bitrate::Manual {
        target_bps: target * 1_000_000,
        peak_bps: Some(peak * 1_000_000),
    };
    let row = |name, group, note, frame, most_fps, spec| BuiltIn {
        name,
        group,
        note,
        frame,
        most_fps,
        spec,
    };
    let h264 = || plain(ExportFormat::Video(VideoCodec::H264));
    let sixty = Some(60.0);
    vec![
        older("Master", VideoCodec::Hevc, Frame::Comp, None, Bitrate::Auto),
        older(
            "YouTube 1080p60",
            VideoCodec::H264,
            Frame::Exactly(1920, 1080),
            sixty,
            mbps(16, 24),
        ),
        older(
            "YouTube 1440p60",
            VideoCodec::Hevc,
            Frame::Exactly(2560, 1440),
            sixty,
            mbps(25, 35),
        ),
        older(
            "YouTube 4K60",
            VideoCodec::Hevc,
            Frame::Exactly(3840, 2160),
            sixty,
            mbps(45, 60),
        ),
        older(
            "Vertical 1080×1920p60",
            VideoCodec::H264,
            Frame::Exactly(1080, 1920),
            sixty,
            mbps(16, 24),
        ),
        row(
            "ProRes 422 HQ",
            Group::Edit,
            "",
            Frame::Comp,
            None,
            ExportSpec {
                depth: BitDepth::Sixteen,
                audio_depth: AudioDepth::TwentyFour,
                ..plain(ExportFormat::Video(VideoCodec::ProRes422Hq))
            },
        ),
        row(
            "Transparent",
            Group::Edit,
            "ProRes 4444",
            Frame::Comp,
            None,
            ExportSpec {
                depth: BitDepth::Sixteen,
                audio_depth: AudioDepth::TwentyFour,
                ..clear(ExportFormat::Video(VideoCodec::ProRes4444))
            },
        ),
        row(
            "PNG images",
            Group::Edit,
            "",
            Frame::Comp,
            None,
            clear(ExportFormat::Images(ImageFormat::Png)),
        ),
        row(
            "OpenEXR images",
            Group::Edit,
            "",
            Frame::Comp,
            None,
            ExportSpec {
                depth: BitDepth::Half,
                ..clear(ExportFormat::Images(ImageFormat::Exr))
            },
        ),
        row(
            "Sound only",
            Group::Edit,
            "WAV",
            Frame::Comp,
            None,
            ExportSpec {
                audio_depth: AudioDepth::TwentyFour,
                ..plain(ExportFormat::Audio(AudioFormat::Wav))
            },
        ),
        row("YouTube", Group::Post, "", Frame::Comp, sixty, h264()),
        row(
            "YouTube 4K",
            Group::Post,
            "",
            Frame::Enlarged(3840, 2160),
            sixty,
            h264(),
        ),
        row(
            "Vertical",
            Group::Post,
            "",
            Frame::Exactly(1080, 1920),
            sixty,
            h264(),
        ),
        row(
            "GIF",
            Group::Post,
            "",
            Frame::Within(480, 480),
            Some(25.0),
            clear(ExportFormat::Gif),
        ),
        row(
            "Stream overlay",
            Group::Live,
            "WebM",
            Frame::Comp,
            sixty,
            clear(ExportFormat::Video(VideoCodec::Vp9)),
        ),
        row(
            "LED wall",
            Group::Live,
            "HAP Q",
            Frame::Comp,
            None,
            ExportSpec {
                audio_depth: AudioDepth::TwentyFour,
                ..plain(ExportFormat::Video(VideoCodec::HapQ))
            },
        ),
    ]
}

fn is_built_in(name: &str) -> bool {
    built_ins().iter().any(|p| p.name == name)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PresetLibrary {
    user: Vec<NamedPreset>,
    unread: Vec<serde_json::Value>,
}

static HELD: HeldFile<PresetLibrary> = HeldFile::new(
    || default_path().map_or_else(PresetLibrary::default, |p| PresetLibrary::load(&p)),
    |library| match default_path() {
        Some(path) => library.save(&path),
        None => Err("this machine has no place to keep presets".to_owned()),
    },
);

impl PresetLibrary {
    /// Read the user's presets from `path`. An absent file is an empty
    /// library; so is a damaged one, because a preset file is a convenience
    /// and refusing to open the export dialog over it would be absurd.
    pub fn load(path: &Path) -> Self {
        let mut library = Self::default();
        let kept = std::fs::read(path)
            .ok()
            .and_then(|text| serde_json::from_slice::<Vec<serde_json::Value>>(&text).ok())
            .unwrap_or_else(|| {
                let _ = std::fs::copy(path, path.with_extension("json.bad"));
                Vec::new()
            });
        for value in kept {
            match older::read(value.clone()) {
                Ok(preset) => library.user.push(preset),
                Err(_) => library.unread.push(value),
            }
        }
        library
    }

    pub fn load_default() -> Self {
        HELD.get()
    }

    pub fn refresh_default() {
        HELD.refresh();
    }

    pub fn change_default(
        edit: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<(), String> {
        HELD.change(edit)
    }

    /// Write the user's presets to `path`, creating the directory. Built-ins
    /// are never written — they are code, and a copy on disk would go stale.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("export presets: {e}"))?;
        }
        let text = self
            .user
            .iter()
            .map(older::write)
            .chain(self.unread.iter().cloned().map(Ok))
            .collect::<Result<Vec<_>, _>>()
            .and_then(|all| serde_json::to_string_pretty(&all))
            .map_err(|e| format!("export presets: {e}"))?;
        lumit_ingress::files::write_whole(path, text.as_bytes())
            .map_err(|e| format!("export presets: {e}"))
    }

    fn has_own(&self, name: &str) -> bool {
        self.user.iter().any(|p| p.name == name)
    }

    /// Every preset the list shows, the user's own first. A name Lumit no
    /// longer offers is in it only while it is one of those `used`.
    pub fn list(&self, comp: Option<&Composition>, used: &[&str]) -> Vec<Listed> {
        let own = self.user.iter().map(|p| Listed {
            name: p.name.clone(),
            group: Group::Own,
            note: "",
            size: None,
        });
        let shipped = built_ins()
            .into_iter()
            .filter(|p| !self.has_own(p.name))
            .filter(|p| p.group != Group::Older || used.contains(&p.name))
            .map(|p| Listed {
                name: p.name.to_owned(),
                group: p.group,
                note: p.note,
                size: p.size(comp),
            });
        own.chain(shipped).collect()
    }

    /// The settings behind `name`, with a built-in's size, frame rate and
    /// loudness worked out for `comp`.
    pub fn get(&self, name: &str, comp: Option<&Composition>) -> Option<ExportSpec> {
        self.user
            .iter()
            .find(|p| p.name == name)
            .map(|p| ExportSpec {
                range: None,
                metadata: Default::default(),
                when_done: Default::default(),
                ..p.spec.clone()
            })
            .or_else(|| {
                built_ins()
                    .into_iter()
                    .find(|p| p.name == name)
                    .map(|p| p.spec_for(comp))
            })
    }

    /// Save `spec` under `name`, replacing a preset of one's own of that name
    /// in place. A new one cannot take the name of a built-in on offer.
    pub fn put(&mut self, name: &str, spec: ExportSpec) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("a preset needs a name".to_owned());
        }
        let on_offer = self.list(None, &[]).iter().any(|p| p.name == name);
        match self.user.iter_mut().find(|p| p.name == name) {
            Some(existing) => existing.spec = spec,
            None if on_offer => {
                return Err(format!(
                    "\"{name}\" is a built-in preset and cannot be replaced"
                ))
            }
            None => self.user.push(NamedPreset {
                name: name.to_owned(),
                spec,
            }),
        }
        Ok(())
    }

    /// Remove a preset of one's own. A built-in and an unknown name both
    /// answer an error rather than a silent no-op, so the dialog can say why.
    pub fn delete(&mut self, name: &str) -> Result<(), String> {
        if !self.has_own(name) {
            return Err(if is_built_in(name) {
                format!("\"{name}\" is a built-in preset and cannot be deleted")
            } else {
                format!("there is no preset called \"{name}\"")
            });
        }
        self.user.retain(|p| p.name != name);
        Ok(())
    }

    pub fn user_count(&self) -> usize {
        self.user.len()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::export::captions::SubtitleFormat;
    use crate::export::container::{Container, Sound};
    use crate::export::outputs::AlsoWrite;
    use crate::export::{AlphaMode, Crop, WhenDone};
    use lumit_core::mixer::LoudnessTarget;
    use lumit_core::model::LinearColour;
    use lumit_core::time::{Duration, FrameRate, Rational};

    fn a_spec() -> ExportSpec {
        let mut spec = ExportSpec {
            format: ExportFormat::Images(lumit_media::encode::ImageFormat::Png),
            target: Some((640, 360)),
            channels: Channels::RgbAlpha,
            depth: lumit_media::encode::BitDepth::Sixteen,
            crop: Crop {
                top: 10,
                left: 20,
                bottom: 30,
                right: 40,
            },
            when_done: WhenDone::OpenFolder,
            ..ExportSpec::default()
        };
        spec.metadata
            .set(lumit_media::encode::Metadata::TITLE, "Scene 1");
        spec.range = Some((12, 48));
        spec
    }

    fn held() -> ExportSpec {
        ExportSpec {
            range: None,
            metadata: Default::default(),
            when_done: WhenDone::default(),
            ..a_spec()
        }
    }

    #[test]
    fn a_preset_from_a_newer_version_is_kept_and_hides_no_other() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("export-presets.json");
        let mut lib = PresetLibrary::default();
        lib.put("Mine", a_spec()).unwrap();
        lib.save(&path).unwrap();
        let read = || -> Vec<serde_json::Value> {
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap()
        };
        let mut kept = read();
        let newer = serde_json::json!({"name": "Newer", "spec": {"format": {"Video": "Later"}}});
        kept.insert(0, newer.clone());
        std::fs::write(&path, serde_json::to_string(&kept).unwrap()).unwrap();

        let mut lib = PresetLibrary::load(&path);
        assert_eq!(lib.get("Mine", None), Some(held()));
        lib.put("Another", a_spec()).unwrap();
        lib.save(&path).unwrap();
        assert!(read().contains(&newer));
        assert_eq!(PresetLibrary::load(&path).user_count(), 2);
    }

    fn newer_kinds() -> PresetLibrary {
        let mut lib = PresetLibrary::default();
        lib.put("Plain", a_spec()).unwrap();
        for (name, format) in [
            ("Still", ExportFormat::Still(ImageFormat::Png)),
            ("Stems", ExportFormat::Stems(AudioFormat::Wav)),
            ("Captions", ExportFormat::Captions(SubtitleFormat::Srt)),
            ("Hap", ExportFormat::Video(VideoCodec::Hap)),
            ("Av1", ExportFormat::Video(VideoCodec::Av1)),
            ("DNxHR", ExportFormat::Video(VideoCodec::DnxhrHqx)),
            ("FFV1", ExportFormat::Video(VideoCodec::Ffv1)),
            ("MPEG-2", ExportFormat::Video(VideoCodec::Mpeg2)),
            ("MP3", ExportFormat::Audio(AudioFormat::Mp3)),
            ("FLAC", ExportFormat::Audio(AudioFormat::Flac)),
            (
                "Mkv",
                ExportFormat::video(VideoCodec::H264, Container::Mkv, Sound::Aac).unwrap(),
            ),
        ] {
            let spec = ExportSpec {
                format,
                bitrate: Bitrate::MaxSize { bytes: 9, aim: 8 },
                audio_depth: AudioDepth::Float,
                also: vec![AlsoWrite {
                    format,
                    suffix: "b".to_owned(),
                    own: Some(ExportSpec::default()),
                }],
                ..a_spec()
            };
            lib.put(name, spec).unwrap();
        }
        lib
    }

    #[test]
    fn presets_saved_before_older_versions_were_catered_for_keep_every_value() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("export-presets.json");
        let lib = newer_kinds();
        std::fs::write(&path, serde_json::to_string(&lib.user).unwrap()).unwrap();
        assert_eq!(PresetLibrary::load(&path), lib);
        lib.save(&path).unwrap();
        assert_eq!(PresetLibrary::load(&path), lib);
    }

    #[test]
    fn version_0_12_1_can_read_every_preset() {
        #[derive(serde::Deserialize)]
        struct Preset {
            #[serde(rename = "name")]
            _name: String,
            spec: Spec,
        }
        #[derive(serde::Deserialize)]
        struct Spec {
            format: Format,
            bitrate: Rate,
            depth: lumit_media::encode::BitDepth,
            audio_depth: Depth,
            also: Vec<Also>,
            target: Option<(u32, u32)>,
        }
        #[derive(serde::Deserialize)]
        struct Also {
            format: Format,
            suffix: String,
        }
        #[derive(Debug, PartialEq, serde::Deserialize)]
        enum Format {
            Video(Codec),
            Images(Image),
            Audio(Sounds),
        }
        #[derive(Debug, PartialEq, serde::Deserialize)]
        enum Codec {
            H264,
            Hevc,
            ProRes422Hq,
            ProRes4444,
        }
        #[derive(Debug, PartialEq, serde::Deserialize)]
        enum Sounds {
            M4a,
            Wav,
        }
        #[derive(Debug, PartialEq, serde::Deserialize)]
        enum Image {
            Png,
        }
        #[derive(Debug, PartialEq, serde::Deserialize)]
        enum Rate {
            Auto,
        }
        #[derive(Debug, PartialEq, serde::Deserialize)]
        enum Depth {
            Sixteen,
            TwentyFour,
        }

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("export-presets.json");
        newer_kinds().save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let read: Vec<Preset> = serde_json::from_str(&text).unwrap();
        let formats: Vec<_> = read.iter().map(|p| &p.spec.format).collect();
        assert_eq!(
            formats,
            [
                &Format::Images(Image::Png),
                &Format::Images(Image::Png),
                &Format::Audio(Sounds::Wav),
                &Format::Video(Codec::H264),
                &Format::Video(Codec::ProRes422Hq),
                &Format::Video(Codec::Hevc),
                &Format::Video(Codec::ProRes422Hq),
                &Format::Video(Codec::ProRes4444),
                &Format::Video(Codec::H264),
                &Format::Audio(Sounds::M4a),
                &Format::Audio(Sounds::Wav),
                &Format::Video(Codec::H264),
            ]
        );
        assert_eq!(read[0].spec.audio_depth, Depth::Sixteen);
        assert_eq!(read[5].spec.depth, lumit_media::encode::BitDepth::Eight);
        for Preset { spec, .. } in &read[1..] {
            assert_eq!(spec.target, a_spec().target);
            assert_eq!(spec.bitrate, Rate::Auto);
            assert_eq!(spec.audio_depth, Depth::TwentyFour);
            assert_eq!(spec.also[0].format, spec.format);
            assert_eq!(spec.also[0].suffix, "b");
        }
    }

    fn comp(width: u32, height: u32, fps: u32) -> Composition {
        Composition {
            graph: None,
            master_volume_db: 0.0,
            master_keys: None,
            master_automation: Default::default(),
            loudness_target: None,
            lighting: Default::default(),
            blending: Default::default(),
            sound_mix: false,
            groups: Vec::new(),
            beat_grid: None,
            id: uuid::Uuid::now_v7(),
            name: "Comp".into(),
            width,
            height,
            frame_rate: FrameRate::new(fps, 1).unwrap(),
            duration: Duration(Rational::new(1, 1).unwrap()),
            background: LinearColour::BLACK,
            work_area: None,
            layers: Vec::new(),
            markers: Vec::new(),
            motion_blur: Default::default(),
            extra: serde_json::Map::new(),
        }
    }

    #[test]
    fn a_preset_is_worked_out_for_the_composition() {
        let lib = PresetLibrary::default();
        let made = |name: &str, comp: &Composition| {
            let spec = lib.get(name, Some(comp)).unwrap();
            spec.check()
                .unwrap_or_else(|e| panic!("{name} is not exportable: {e}"));
            (spec.target, spec.fps)
        };
        let (hd, tall) = (comp(1920, 1080, 120), comp(1080, 1920, 24));
        for (name, on_hd, on_tall) in [
            ("ProRes 422 HQ", (None, None), (None, None)),
            ("Transparent", (None, None), (None, None)),
            ("PNG images", (None, None), (None, None)),
            ("OpenEXR images", (None, None), (None, None)),
            ("Sound only", (None, None), (None, None)),
            ("YouTube", (None, Some(60.0)), (None, None)),
            (
                "YouTube 4K",
                (Some((3840, 2160)), Some(60.0)),
                (Some((2160, 3840)), None),
            ),
            ("Vertical", (Some((1080, 1920)), Some(60.0)), (None, None)),
            (
                "GIF",
                (Some((480, 270)), Some(25.0)),
                (Some((270, 480)), None),
            ),
            ("Stream overlay", (None, Some(60.0)), (None, None)),
            ("LED wall", (None, None), (None, None)),
            ("Master", (None, None), (None, None)),
            (
                "YouTube 1080p60",
                (None, Some(60.0)),
                (Some((1920, 1080)), None),
            ),
            (
                "YouTube 1440p60",
                (Some((2560, 1440)), Some(60.0)),
                (Some((2560, 1440)), None),
            ),
            (
                "YouTube 4K60",
                (Some((3840, 2160)), Some(60.0)),
                (Some((3840, 2160)), None),
            ),
            (
                "Vertical 1080×1920p60",
                (Some((1080, 1920)), Some(60.0)),
                (None, None),
            ),
        ] {
            assert_eq!(made(name, &hd), on_hd, "{name}");
            assert_eq!(made(name, &tall), on_tall, "{name}");
        }
        assert_eq!(made("GIF", &comp(320, 200, 12)), (None, None));
        let mut quiet = comp(1920, 1080, 24);
        quiet.loudness_target = Some(LoudnessTarget {
            lufs: -14.0,
            true_peak_db: -1.0,
        });
        let loudness = lib.get("YouTube", Some(&quiet)).unwrap().loudness;
        assert_eq!(
            loudness.map(|l| (l.lufs, l.true_peak_db)),
            Some((-14.0, -1.0))
        );
        for (name, alpha) in [
            ("Transparent", AlphaMode::Straight),
            ("OpenEXR images", AlphaMode::Premultiplied),
            ("Stream overlay", AlphaMode::Straight),
        ] {
            let spec = lib.get(name, None).unwrap();
            assert_eq!((spec.channels, spec.alpha), (Channels::RgbAlpha, alpha));
        }
    }

    #[test]
    fn a_preset_of_ones_own_keeps_the_name_a_built_in_takes() {
        let mut lib = PresetLibrary {
            user: vec![NamedPreset {
                name: "GIF".to_owned(),
                spec: a_spec(),
            }],
            unread: Vec::new(),
        };
        let hd = comp(1920, 1080, 60);
        let groups = |lib: &PresetLibrary| -> Vec<Group> {
            let list = lib.list(None, &[]).into_iter();
            list.filter(|p| p.name == "GIF").map(|p| p.group).collect()
        };
        assert_eq!(groups(&lib), [Group::Own]);
        assert_eq!(lib.get("GIF", Some(&hd)), Some(held()));
        lib.put("GIF", ExportSpec::default()).unwrap();
        assert_eq!(lib.get("GIF", Some(&hd)), Some(ExportSpec::default()));
        lib.delete("GIF").unwrap();
        assert_eq!(groups(&lib), [Group::Post]);
        assert!(lib.put("GIF", a_spec()).is_err());
        assert!(lib.delete("GIF").is_err());
        lib.put("Master", a_spec()).unwrap();
        assert_eq!(lib.get("Master", Some(&hd)), Some(held()));
    }

    #[test]
    fn a_name_no_longer_offered_is_listed_only_while_it_is_used() {
        let lib = PresetLibrary::default();
        let has = |used: &[&str]| lib.list(None, used).iter().any(|p| p.name == "Master");
        assert!(!has(&[]) && !has(&["YouTube"]) && has(&["Master"]));
    }
}
