use super::caps::format_caps;
use super::driving::finished::to_be_written;
use super::export_format;
use super::names::{filled, writable};
use super::taken::{free_beside, Writes};
use super::with_format_extension;
use crate::api::export::files::{BridgeExportFile, BridgeExportList, BridgeExportName};
use crate::api::export::{BridgeCaptionsOut, BridgeExportSpec};
use lumit_render::export::format::AudioDepth;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use uuid::Uuid;

const MOST_KEPT: usize = 200;
const VERSION: &str = "{version}";

fn writes(file: &BridgeExportName) -> Writes<'_> {
    Writes {
        codec: &file.codec,
        captions: file.captions,
        also: &[],
        stems: &file.stems,
    }
}

pub(crate) fn names(asked: &[BridgeExportName]) -> Vec<String> {
    let landed = |file: &&BridgeExportName| !file.landed.is_empty();
    let mut claims = to_be_written(None);
    for file in asked.iter().filter(landed) {
        claims.extend(writes(file).files(&file.landed));
    }
    let mut named_as = Vec::new();
    for file in asked {
        if landed(&file) {
            named_as.push(file.landed.clone());
            continue;
        }
        let writes = writes(file);
        let claimed = |path: &str| writes.claimed(path, &claims).is_some();
        let taken = |path: &str| claimed(path) || writes.there(path).is_some();
        let in_the_way = |path: &str| {
            if file.over {
                claimed(path)
            } else {
                taken(path)
            }
        };
        let named = |version: &str| {
            let stem = filled(&file.name, &file.words).replace(VERSION, version);
            let path = Path::new(&file.folder).join(writable(&stem, &file.after));
            with_format_extension(&path.to_string_lossy(), &file.codec)
        };
        let path = if file.name.contains(VERSION) {
            (1..10_000)
                .map(|n| named(&format!("v{n}")))
                .find(|path| !taken(path))
                .unwrap_or_else(|| named("v1"))
        } else {
            named("")
        };
        let path = if in_the_way(&path) {
            free_beside(path, in_the_way)
        } else {
            path
        };
        claims.extend(writes.files(&path));
        named_as.push(path);
    }
    named_as
}

pub(crate) fn rows(spec: BridgeExportSpec) -> Vec<BridgeExportFile> {
    let own = |codec: String| {
        let caps = format_caps(&codec);
        let depth = caps.audio_depths.contains(&spec.audio_depth);
        BridgeExportSpec {
            codec,
            bitrate_mbps: 0.0,
            peak_mbps: 0.0,
            max_bytes: 0,
            bitrate_auto: true,
            constant_bitrate: false,
            alpha_channel: spec.alpha_channel && caps.alpha,
            audio_depth: if depth { spec.audio_depth } else { 0 },
            captions: match spec.captions {
                _ if !caps.video => BridgeCaptionsOut::Burn,
                BridgeCaptionsOut::Embed if !caps.subtitles => BridgeCaptionsOut::Srt,
                same => same,
            },
            also: Vec::new(),
            stems: false,
            ..spec.clone()
        }
    };
    let mut rows: Vec<_> = spec
        .also
        .iter()
        .map(|also| {
            let codec = also.codec.clone();
            let spec = match also.spec.clone() {
                Some(spec) => BridgeExportSpec { codec, ..spec },
                None => own(codec),
            };
            (also.suffix.clone(), spec)
        })
        .collect();
    if spec.stems {
        let pcm =
            export_format(&spec.codec).is_ok_and(|f| f.audio_codec(AudioDepth::default()).is_pcm());
        let codec = if pcm { "wav_stems" } else { "m4a_stems" };
        rows.push((String::new(), own(codec.to_owned())));
    }
    let first = BridgeExportSpec {
        also: Vec::new(),
        stems: false,
        ..spec
    };
    std::iter::once((String::new(), first))
        .chain(rows)
        .map(|(name, spec)| BridgeExportFile { name, spec })
        .collect()
}

pub(crate) fn captions_beside(spec: BridgeExportSpec) -> Option<BridgeExportSpec> {
    let codec = match spec.captions {
        BridgeCaptionsOut::Srt => "srt",
        BridgeCaptionsOut::Vtt => "vtt",
        BridgeCaptionsOut::Burn | BridgeCaptionsOut::Embed => return None,
    };
    Some(BridgeExportSpec {
        codec: codec.to_owned(),
        captions: BridgeCaptionsOut::Burn,
        also: Vec::new(),
        stems: false,
        ..spec
    })
}

pub(crate) fn shared(from: &BridgeExportSpec, onto: BridgeExportSpec) -> BridgeExportSpec {
    BridgeExportSpec {
        range_start_frame: from.range_start_frame,
        range_end_frame: from.range_end_frame,
        quality_divisor: from.quality_divisor,
        effects: from.effects,
        honour_solo: from.honour_solo,
        render_guides: from.render_guides,
        use_proxies: from.use_proxies,
        motion_blur: from.motion_blur,
        retime_blend: from.retime_blend,
        make_a_noise: from.make_a_noise,
        open_folder: from.open_folder,
        ..onto
    }
}

pub(crate) fn fitted(
    spec: BridgeExportSpec,
    was: &BridgeExportSpec,
    now: &BridgeExportSpec,
) -> BridgeExportSpec {
    let size = |of: &BridgeExportSpec| (of.width, of.height);
    let (width, height) = match size(&spec) == size(was) {
        true => size(now),
        false => size(&spec),
    };
    BridgeExportSpec {
        width,
        height,
        fps: if spec.fps == was.fps {
            now.fps
        } else {
            spec.fps
        },
        ..spec
    }
}

#[cfg(feature = "media")]
pub(crate) fn from_one_render(
    lead: &BridgeExportSpec,
    other: &BridgeExportSpec,
    (width, height): (u32, u32),
) -> bool {
    let read = |spec| super::to_export_spec(spec, width, height);
    let (Ok(lead), Ok(other)) = (read(lead), read(other)) else {
        return false;
    };
    !lead.stems && lumit_render::export::outputs::from_one_render(&lead, &other)
}

#[cfg(not(feature = "media"))]
pub(crate) fn from_one_render(
    _lead: &BridgeExportSpec,
    _other: &BridgeExportSpec,
    _size: (u32, u32),
) -> bool {
    false
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Kept {
    comps: Vec<(Uuid, BridgeExportList)>,
}

fn kept_at() -> Option<PathBuf> {
    Some(lumit_project::export_defaults_path()?.with_file_name("export-last.json"))
}

fn read(path: &Path) -> Kept {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

pub(crate) fn last(comp: Uuid) -> Option<BridgeExportList> {
    let kept = read(&kept_at()?);
    let mut found = kept.comps.into_iter().filter(|(of, _)| *of == comp);
    found.next().map(|(_, list)| list)
}

pub(crate) fn keep(comp: Uuid, list: BridgeExportList) {
    let Some(path) = kept_at() else {
        return;
    };
    keep_at(&path, comp, list);
}

fn keep_at(path: &Path, comp: Uuid, list: BridgeExportList) {
    static KEEPING: Mutex<()> = Mutex::new(());
    let _one = KEEPING.lock().unwrap_or_else(PoisonError::into_inner);
    let mut kept = read(path);
    kept.comps.retain(|(of, _)| *of != comp);
    kept.comps.insert(0, (comp, list));
    kept.comps.truncate(MOST_KEPT);
    if let (Some(dir), Ok(text)) = (path.parent(), serde_json::to_string(&kept)) {
        let _ = std::fs::create_dir_all(dir);
        let _ = lumit_ingress::files::write_whole(path, text.as_bytes());
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    #[cfg(feature = "media")]
    use crate::api::export::BridgeExportAlso;

    #[cfg(feature = "media")]
    fn named(folder: &Path, name: &str, codec: &str) -> BridgeExportName {
        BridgeExportName {
            folder: folder.to_string_lossy().into_owned(),
            name: name.into(),
            words: vec![("comp".into(), "Night / day".into())],
            after: String::new(),
            codec: codec.into(),
            captions: BridgeCaptionsOut::Burn,
            stems: Vec::new(),
            over: false,
            landed: String::new(),
        }
    }

    #[cfg(feature = "media")]
    fn leaves(asked: &[BridgeExportName]) -> Vec<String> {
        names(asked)
            .iter()
            .map(|path| {
                Path::new(path)
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect()
    }

    #[test]
    #[cfg(feature = "media")]
    fn each_file_of_the_list_has_a_name_of_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str, codec: &str| named(dir.path(), name, codec);
        std::fs::write(dir.path().join("Night _ day.mov"), b"finished").unwrap();
        std::fs::write(dir.path().join("cut v1.mp4"), b"finished").unwrap();
        let over = BridgeExportName {
            over: true,
            ..file("{comp}", "prores_hq")
        };
        let asked = [
            file("{comp}", "h264"),
            file("{comp}", "hevc"),
            file("{comp}", "prores_4444"),
            over.clone(),
            over,
            file("cut {version}", "h264"),
            file("cut {version}", "h264"),
            file("{comp}", "wav"),
            file("{comp}", "wav_stems"),
            BridgeExportName {
                after: " - Verse".into(),
                ..file("{comp}", "h264")
            },
        ];
        assert_eq!(
            leaves(&asked),
            [
                "Night _ day.mp4",
                "Night _ day_2.mp4",
                "Night _ day_2.mov",
                "Night _ day.mov",
                "Night _ day_3.mov",
                "cut v2.mp4",
                "cut v3.mp4",
                "Night _ day.wav",
                "Night _ day.wav",
                "Night _ day - Verse.mp4",
            ]
        );
    }

    #[test]
    #[cfg(feature = "media")]
    fn a_captions_file_beside_a_video_is_not_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let video = BridgeExportName {
            captions: BridgeCaptionsOut::Srt,
            ..named(dir.path(), "cut", "h264")
        };
        let captions = named(dir.path(), "cut", "srt");
        let both = [video.clone(), captions.clone()];
        assert_eq!(leaves(&both), ["cut.mp4", "cut_2.srt"]);
        assert_eq!(leaves(&[captions, video]), ["cut.srt", "cut_2.mp4"]);
    }

    #[test]
    #[cfg(feature = "media")]
    fn a_stem_is_not_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let stems = |name: &str| BridgeExportName {
            stems: vec!["Music".into(), "Voice".into()],
            ..named(dir.path(), name, "wav_stems")
        };
        let sound = named(dir.path(), "cut - Voice", "wav");
        let both = [stems("cut"), sound.clone(), stems("cut")];
        assert_eq!(leaves(&both), ["cut.wav", "cut - Voice_2.wav", "cut_2.wav"]);
        assert_eq!(
            leaves(&[sound, stems("cut")]),
            ["cut - Voice.wav", "cut_2.wav"]
        );
        std::fs::write(dir.path().join("cut - Music.wav"), b"finished").unwrap();
        assert_eq!(leaves(&[stems("cut")]), ["cut_2.wav"]);
        assert_eq!(leaves(&[stems("take {version}")]), ["take v1.wav"]);
        std::fs::write(dir.path().join("take v1 - Voice.wav"), b"finished").unwrap();
        assert_eq!(leaves(&[stems("take {version}")]), ["take v2.wav"]);
        let over = BridgeExportName {
            over: true,
            ..stems("cut")
        };
        assert_eq!(leaves(&[over]), ["cut.wav"]);
    }

    #[test]
    #[cfg(feature = "media")]
    fn overwriting_keeps_off_the_files_already_sent() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name).to_string_lossy().into_owned();
        std::fs::write(at("cut.mp4"), b"the first").unwrap();
        std::fs::write(at("cut_2.mp4"), b"the second").unwrap();
        let file = BridgeExportName {
            over: true,
            ..named(dir.path(), "cut", "h264")
        };
        let sent = |name: &str| BridgeExportName {
            landed: at(name),
            ..file.clone()
        };
        let second = [sent("cut.mp4"), file.clone()];
        assert_eq!(leaves(&second), ["cut.mp4", "cut_2.mp4"]);
        let first = [file.clone(), sent("cut_2.mp4")];
        assert_eq!(leaves(&first), ["cut.mp4", "cut_2.mp4"]);
    }

    #[test]
    fn a_name_can_be_written_on_every_disk() {
        assert_eq!(writable("Titles", " - Verse"), "Titles - Verse");
        assert_eq!(writable("con", ""), "_con");
        assert_eq!(writable("Com3.final", ""), "_Com3.final");
        assert_eq!(writable("Com30", ""), "Com30");
        assert_eq!(writable("CON", " - Verse"), "CON - Verse");
        let long = writable(&"音".repeat(300), " - Verse");
        assert!(long.len() <= 200 && long.ends_with("音 - Verse"));
        assert!(writable("a", &"b".repeat(400)).len() < 200);
    }

    #[test]
    fn a_file_keeps_what_was_changed_when_its_preset_is_fitted_again() {
        let sized = |width, height, fps| BridgeExportSpec {
            width,
            height,
            fps,
            ..BridgeExportSpec::default()
        };
        let read = |spec: BridgeExportSpec| (spec.width, spec.height, spec.fps);
        let (was, now) = (sized(3840, 2160, 60.0), sized(2160, 3840, 0.0));
        let fit = |spec| read(fitted(spec, &was, &now));
        assert_eq!(fit(was.clone()), (2160, 3840, 0.0));
        assert_eq!(fit(sized(1280, 720, 60.0)), (1280, 720, 0.0));
        assert_eq!(fit(sized(3840, 2160, 24.0)), (2160, 3840, 24.0));
    }

    #[test]
    #[cfg(feature = "media")]
    fn files_written_beside_another_become_rows_of_their_own() {
        let also = |codec: &str, suffix: &str| BridgeExportAlso {
            codec: codec.into(),
            suffix: suffix.into(),
            spec: None,
        };
        let found = rows(BridgeExportSpec {
            codec: "prores_4444".into(),
            alpha_channel: true,
            audio_depth: 24,
            also: vec![also("h264", "_small"), also("png", "")],
            stems: true,
            captions: BridgeCaptionsOut::Embed,
            ..BridgeExportSpec::default()
        });
        let said: Vec<_> = found
            .iter()
            .map(|f| (f.spec.codec.as_str(), f.name.as_str(), f.spec.alpha_channel))
            .collect();
        assert_eq!(
            said,
            [
                ("prores_4444", "", true),
                ("h264", "_small", false),
                ("png", "", true),
                ("wav_stems", "", false),
            ]
        );
        assert_eq!(
            (found[0].spec.audio_depth, found[1].spec.audio_depth),
            (24, 0)
        );
        let captions: Vec<_> = found.iter().map(|f| f.spec.captions).collect();
        assert_eq!(
            captions,
            [
                BridgeCaptionsOut::Embed,
                BridgeCaptionsOut::Embed,
                BridgeCaptionsOut::Srt,
                BridgeCaptionsOut::Burn,
            ]
        );
        assert!(found
            .iter()
            .all(|f| f.spec.also.is_empty() && !f.spec.stems));
        for file in &found {
            let read = crate::export::to_export_spec(&file.spec, 640, 360).unwrap();
            assert!(read.check().is_ok(), "{}", file.spec.codec);
        }
    }

    #[test]
    #[cfg(feature = "media")]
    fn files_share_a_render_only_when_they_come_out_the_same() {
        let of = |codec: &str| BridgeExportSpec {
            codec: codec.into(),
            ..BridgeExportSpec::default()
        };
        let alike = |a: &BridgeExportSpec, b: &BridgeExportSpec| from_one_render(a, b, (640, 360));
        assert!(alike(&of("h264"), &of("hevc")));
        assert!(alike(&of("h264"), &of("prores_hq")));
        let captioned = |codec: &str, captions| BridgeExportSpec {
            captions,
            ..of(codec)
        };
        let (srt, embed) = (BridgeCaptionsOut::Srt, BridgeCaptionsOut::Embed);
        assert!(alike(&captioned("h264", srt), &captioned("hevc", srt)));
        assert!(!alike(&captioned("h264", srt), &of("hevc")));
        assert!(!alike(&captioned("h264", embed), &of("png")));
        let beside = captions_beside(captioned("hevc", srt)).unwrap();
        assert_eq!(beside.codec, "srt");
        assert!(captions_beside(of("hevc")).is_none());
        assert!(!alike(&of("h264"), &of("gif")));
        assert!(!alike(&of("h264"), &of("wav")));
        let small = BridgeExportSpec {
            bitrate_auto: false,
            bitrate_mbps: 8.0,
            width: 180,
            height: 320,
            fill: true,
            ..of("hevc")
        };
        let clear = BridgeExportSpec {
            alpha_channel: true,
            depth: 16,
            include_audio: false,
            ..of("prores_4444")
        };
        assert!(alike(&of("h264"), &small) && alike(&small, &clear));
        for apart in [
            BridgeExportSpec {
                fps: 12.0,
                ..of("hevc")
            },
            BridgeExportSpec {
                effects: false,
                ..of("hevc")
            },
            BridgeExportSpec {
                audio_channels: 1,
                ..of("hevc")
            },
        ] {
            assert!(!alike(&of("h264"), &apart));
        }
        let both = BridgeExportSpec {
            also: vec![BridgeExportAlso {
                codec: "hevc".into(),
                suffix: "_small".into(),
                spec: Some(small.clone()),
            }],
            ..of("h264")
        };
        let read = crate::export::to_export_spec(&both, 640, 360).unwrap();
        assert!(read.check().is_ok());
        assert_eq!(read.also[0].own.as_ref().unwrap().target, Some((180, 320)));
        let back = crate::export::from_export_spec(&read).unwrap();
        let own = back.also[0].spec.as_ref().unwrap();
        assert_eq!((own.width, own.height), (small.width, small.height));
        assert_eq!((own.fill, own.bitrate_mbps), (true, 8.0));
    }

    #[test]
    fn a_composition_opens_on_what_it_was_last_exported_as() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("kept").join("last.json");
        let list = |name: &str| BridgeExportList {
            files: vec![BridgeExportFile {
                name: name.into(),
                spec: BridgeExportSpec::default(),
            }],
            folder: "/films".into(),
            span: "wholeComp".into(),
            over: false,
            trimmed: 0,
            frames: 0,
        };
        let (one, two) = (Uuid::now_v7(), Uuid::now_v7());
        keep_at(&path, one, list("first"));
        keep_at(&path, two, list("other"));
        keep_at(&path, one, list("second"));
        let kept = read(&path);
        assert_eq!(kept.comps, [(one, list("second")), (two, list("other"))]);
        for _ in 0..MOST_KEPT {
            keep_at(&path, Uuid::now_v7(), list("more"));
        }
        assert_eq!(read(&path).comps.len(), MOST_KEPT);
        std::fs::write(&path, b"{half").unwrap();
        assert!(read(&path).comps.is_empty());
    }
}
