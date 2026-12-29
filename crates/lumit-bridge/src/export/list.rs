use super::names::filled;
use super::taken::{free_beside, path_taken, same_file};
use super::with_format_extension;
use crate::api::export::files::{BridgeExportList, BridgeExportName};
use crate::api::export::BridgeExportSpec;
use std::path::{Path, PathBuf};
use uuid::Uuid;

const MOST_KEPT: usize = 200;
const VERSION: &str = "{version}";

pub(crate) fn names(asked: &[BridgeExportName]) -> Vec<String> {
    let mut ours: Vec<(bool, String)> = Vec::new();
    for file in asked {
        let stems = file.codec.ends_with("_stems");
        let in_list = |path: &str| {
            ours.iter()
                .any(|(of_stems, other)| *of_stems == stems && same_file(other, path))
        };
        let taken =
            |path: &str| in_list(path) || path_taken(path, &file.codec, file.captions, &file.also);
        let named = |version: &str| {
            let stem = filled(&file.name, &file.words).replace(VERSION, version);
            let path = Path::new(&file.folder).join(format!("{stem}{}", file.after));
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
        let clear = if file.over {
            !in_list(&path)
        } else {
            !taken(&path)
        };
        let path = if clear {
            path
        } else {
            free_beside(path, taken)
        };
        ours.push((stems, path));
    }
    ours.into_iter().map(|(_, path)| path).collect()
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
#[cfg(feature = "media")]
pub(crate) fn from_one_render(
    lead: &BridgeExportSpec,
    other: &BridgeExportSpec,
    (width, height): (u32, u32),
) -> bool {
    use lumit_render::export::outputs::{spec_for, AlsoWrite};
    let read = |spec| super::to_export_spec(spec, width, height);
    let (Ok(lead), Ok(other)) = (read(lead), read(other)) else {
        return false;
    };
    let also = AlsoWrite {
        format: other.format,
        suffix: String::new(),
    };
    lead.format.resumable()
        && other.format.resumable()
        && !lead.stems
        && spec_for(&lead, &also) == other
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
    use crate::api::export::files::BridgeExportFile;
    use crate::api::export::BridgeCaptionsOut;

    fn named(folder: &Path, name: &str, codec: &str) -> BridgeExportName {
        BridgeExportName {
            folder: folder.to_string_lossy().into_owned(),
            name: name.into(),
            words: vec![("comp".into(), "Night / day".into())],
            after: String::new(),
            codec: codec.into(),
            captions: BridgeCaptionsOut::Burn,
            also: Vec::new(),
            over: false,
        }
    }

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
    fn files_share_a_render_only_when_they_come_out_the_same() {
        let of = |codec: &str| BridgeExportSpec {
            codec: codec.into(),
            ..BridgeExportSpec::default()
        };
        let alike = |a: &BridgeExportSpec, b: &BridgeExportSpec| from_one_render(a, b, (640, 360));
        assert!(alike(&of("h264"), &of("hevc")));
        assert!(alike(&of("h264"), &of("prores_hq")));
        assert!(!alike(&of("h264"), &of("gif")));
        assert!(!alike(&of("h264"), &of("wav")));
        let own = BridgeExportSpec {
            bitrate_auto: false,
            bitrate_mbps: 8,
            ..of("hevc")
        };
        assert!(!alike(&of("h264"), &own));
        assert!(alike(&own, &of("h264")));
        let small = BridgeExportSpec {
            width: 320,
            height: 180,
            ..of("hevc")
        };
        assert!(!alike(&of("h264"), &small));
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
