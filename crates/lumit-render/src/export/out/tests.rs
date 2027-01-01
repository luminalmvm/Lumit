use super::*;
use crate::export::outputs::AlsoWrite;
use crate::export::resume::folder;
use crate::export::tests::lone_files::names;
use crate::export::tests::{solid_doc, spec};
use crate::export::{cause, sink, start, Bitrate, Channels, ExportEvent, ExportFormat};
use lumit_media::encode::{sequence_frame_path, ImageFormat, VideoCodec};
use std::sync::Mutex;

pub(in crate::export) static STOPPED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

const H264: ExportFormat = ExportFormat::Video(VideoCodec::H264);
const PNG: ExportFormat = ExportFormat::Images(ImageFormat::Png);
const TOTAL: usize = 40;

fn also(format: ExportFormat, suffix: &str, own: Option<ExportSpec>) -> AlsoWrite {
    AlsoWrite {
        format,
        suffix: suffix.into(),
        own,
    }
}

struct Ended {
    why: String,
    landed: Vec<PathBuf>,
    failed: Vec<PathBuf>,
    left: Option<usize>,
}

fn ended(out: &Path, setup: ExportSpec, blocked: &[&str]) -> Option<Ended> {
    let (doc, comp) = solid_doc(64, 32);
    let setup = ExportSpec {
        range: Some((0, TOTAL)),
        ..setup
    };
    let dir = out.parent().unwrap();
    let handle = start(doc, comp, vec![], out.to_path_buf(), setup);
    let mut blocks = blocked.iter();
    loop {
        match handle.events.recv().unwrap() {
            ExportEvent::Progress { total, .. } if total > 0 => {
                for name in blocks.by_ref() {
                    let hidden = names(dir).into_iter().find(|n| n.starts_with(".lumit"));
                    std::fs::create_dir(dir.join(hidden.unwrap()).join(name)).unwrap();
                }
            }
            ExportEvent::Done(_) => panic!("a file could not be written"),
            ExportEvent::Failed(why) if why.starts_with("export renderer:") => {
                lumit_gpu::no_adapter();
                return None;
            }
            ExportEvent::Failed(why) => {
                let landed = handle.landed();
                return Some(Ended {
                    why,
                    landed: landed.files,
                    failed: landed.failed,
                    left: handle.left().map(|left| left.frames),
                });
            }
            _ => {}
        }
    }
}

fn frames(file: &Path) -> usize {
    let index = lumit_media::index::build_frame_index(file).unwrap();
    index.frame_count()
}

#[test]
fn a_file_that_cannot_start_leaves_the_rest_as_they_would_be_alone() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("shot.webm");
    let see_through = ExportSpec {
        bitrate: Bitrate::MaxSize {
            bytes: 9_000,
            aim: 9_000,
        },
        channels: Channels::RgbAlpha,
        also: vec![
            also(PNG, "", Some(spec(PNG, 64, 32))),
            also(H264, "", Some(spec(H264, 64, 32))),
        ],
        ..spec(ExportFormat::Video(VideoCodec::Vp9), 64, 32)
    };
    let Some(end) = ended(&out, see_through, &[]) else {
        return;
    };
    assert_eq!(end.why, "shot.webm: Too big for 0 MB");
    assert_eq!((end.landed.len(), end.failed), (2, vec![out]));
    assert_eq!(names(dir.path()).len(), TOTAL + 1);
    assert_eq!(frames(&dir.path().join("shot.mp4")), TOTAL);

    let (doc, comp) = solid_doc(64, 32);
    let alone = dir.path().join("alone.png");
    let one = ExportSpec {
        range: Some((0, 1)),
        ..spec(PNG, 64, 32)
    };
    crate::export::tests::run_now(&doc, comp, &alone, &one)
        .unwrap()
        .unwrap();
    let [beside, alone] = [dir.path().join("shot.png"), alone]
        .map(|file| std::fs::read(sequence_frame_path(&file, 1)).unwrap());
    assert!(beside == alone);
}

#[test]
fn a_file_that_fails_partway_leaves_the_rest_to_finish() {
    for (lead, beside) in [(H264, PNG), (PNG, H264)] {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("shot").with_extension(lead.extension());
        let both = ExportSpec {
            also: vec![also(beside, "", None)],
            ..spec(lead, 64, 32)
        };
        let Some(end) = ended(&out, both, &["shot.00030.png"]) else {
            return;
        };
        assert!(end.why.starts_with("shot.png: "));
        assert!(end.left.is_none(), "there is nothing to carry on");
        assert_eq!(names(dir.path()), ["shot.mp4"], "{}", end.why);
        assert_eq!(end.landed, [dir.path().join("shot.mp4")]);
        assert_eq!(end.failed, [dir.path().join("shot.png")]);
        assert_eq!(frames(&end.landed[0]), TOTAL);
    }
}

#[test]
fn an_export_ends_once_every_file_has_failed_and_keeps_what_it_drew() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("shot.png");
    let both = ExportSpec {
        also: vec![also(PNG, "_b", None)],
        ..spec(PNG, 64, 32)
    };
    let blocks = ["shot.00030.png", "shot_b.00020.png"];
    let Some(end) = ended(&out, both, &blocks) else {
        return;
    };
    assert!(end.landed.is_empty());
    assert_eq!(end.left, Some(18), "{}", end.why);
    assert_eq!(names(dir.path()), [] as [&str; 0]);
}

#[test]
fn a_failure_keeps_its_kind_whatever_it_says() {
    let [used, refused] = [32, 5].map(std::io::Error::from_raw_os_error);
    let in_the_way = |why| folder::could_not_replace(Path::new("out/shot.mp4"), why);
    for (error, kind) in [
        ("Too big for 3 MB", "size"),
        ("shot.webm: Too big for 3 MB", "size"),
        ("Could not fit in 3 MB", "size"),
        ("a.mp4: ffmpeg: No space left on device", "no_room"),
        (
            "a.mp4: ffmpeg: opening: AVERROR(-13): `Permission denied`",
            "denied",
        ),
        ("this is missing.mp4: is a directory", "other"),
        (
            "could not replace a.mp4: Denied. (os error 5). The export was saved as a_1.mp4",
            "os_5",
        ),
        (
            &format!("{}. Saved as shot_1.mp4", in_the_way(&used)),
            "os_32",
        ),
        (
            &format!("{}. Saved as shot_1.mp4", in_the_way(&refused)),
            "os_5",
        ),
    ] {
        assert_eq!(cause::cause(error), kind, "{error}");
    }
    assert!(in_the_way(&refused).starts_with("shot.mp4: "));
    if cfg!(windows) {
        assert_eq!(in_the_way(&used), "shot.mp4 is in use (os error 32)");
    }
}

#[test]
fn a_full_disk_costs_the_file_that_met_it_only_when_that_saves_another() {
    let (doc, comp) = solid_doc(64, 32);
    let comp = doc.comp(comp).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let (tx, _events) = std::sync::mpsc::channel();
    let full = "ffmpeg: No space left on device";
    for (total, saved) in [(10, true), (100, false)] {
        let mut outs: Vec<_> = ["a.png", "b.png"]
            .map(|name| {
                let (spec, path) = (spec(PNG, 64, 32), dir.path().join(name));
                let words = captions::Embedded::of(&doc, comp.id, &spec, &|| false);
                let sink = sink::open(
                    &spec,
                    comp,
                    &path,
                    30.0,
                    false,
                    &words,
                    None,
                    &tx,
                    0,
                    #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
                    None,
                );
                Out::new(spec, path, words, sink.unwrap(), comp)
            })
            .into();
        let (_, mut writers): (Vec<_>, Vec<_>) = outs.iter_mut().map(Out::split).unzip();
        for file in &mut writers {
            for _ in 0..6 {
                file.sink.write_rgba(&[90; 64 * 32 * 4]).unwrap();
            }
            file.sink.finish().unwrap();
        }
        let ended = fail(&mut writers, 0, full.into(), (6, total));
        assert_eq!(ended.is_ok(), saved);
        assert_eq!((writers[0].over(), writers[1].over()), (saved, false));
        let kept = names(dir.path());
        let has = |name| kept.iter().any(|file| file.starts_with(name));
        assert_eq!((has("a."), has("b.")), (!saved, true));
    }
}
