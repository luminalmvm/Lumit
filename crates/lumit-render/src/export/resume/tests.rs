#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::*;
use crate::export::container::{Container, Sound};
use crate::export::tests::{solid_doc, spec};
use lumit_core::time::{CompTime, Rational};
use lumit_media::encode::{ImageFormat, VideoCodec};

#[test]
#[ignore = "requires desktop video encoders and a GPU"]
fn revised_export_keeps_the_prefix_and_replaces_the_changed_frames() {
    use VideoCodec::*;
    for (codec, extension) in [
        (H264, "mp4"),
        (Hevc, "mp4"),
        (Vp9, "webm"),
        (Av1, "webm"),
        (QtAnimation, "mov"),
        (HapQ, "mov"),
        (ProRes422Proxy, "mov"),
        (ProRes422Lt, "mov"),
        (ProRes422, "mov"),
        (ProRes422Hq, "mov"),
        (ProRes4444, "mov"),
        (ProRes4444Xq, "mov"),
        (DnxhrSq, "mov"),
        (DnxhrHqx, "mov"),
        (CineForm, "mov"),
        (UtVideo, "mov"),
        (MagicYuv, "mov"),
        (Jpeg2000, "mov"),
        (MotionJpeg, "mov"),
        (Mpeg2, "mp4"),
        (Ffv1, "mkv"),
    ] {
        check(ExportFormat::Video(codec), extension);
    }
    for codec in [H264, Hevc, Vp9, Av1, ProRes422, Dnxhr444, CineForm, Mpeg2] {
        let mkv = ExportFormat::video(codec, Container::Mkv, Sound::usual(codec)).unwrap();
        check(mkv, "mkv");
    }
    for format in [ImageFormat::Png, ImageFormat::Tiff, ImageFormat::Exr] {
        check(ExportFormat::Images(format), format.extension());
    }
}

#[test]
fn a_resumed_export_redraws_what_was_drawn_before_its_analysis() {
    let (mut doc, child) = solid_doc(16, 16);
    let depth = lumit_core::fx::builtins::instantiate(lumit_core::planes::DEPTH).unwrap();
    let effect = depth.id;
    let mut parent = doc.comp(child).unwrap().clone();
    let id = Uuid::now_v7();
    parent.id = id;
    parent.layers[0].id = Uuid::now_v7();
    parent.layers[0].kind = lumit_core::model::LayerKind::Precomp { comp: child };
    parent.layers[0].effects.push(depth);
    Arc::make_mut(&mut doc)
        .items
        .push(ProjectItem::Composition(parent.into()));
    let plane = crate::planes::PlaneOut {
        width: 16,
        height: 16,
        kind: crate::planes::PlaneKind::Depth,
        data: vec![128; 16 * 16 * 2],
    };
    let run = crate::planes::run_from_planes(30.0, 2, "test", &[(0, plane.clone()), (1, plane)]);
    let before = Arc::new(ExportAnalyses::default());
    let mut after = ExportAnalyses::default();
    after.planes.insert(effect, Arc::new(run.unwrap()));
    let after = Arc::new(after);

    let comp = doc.comp(id).unwrap();
    let setup = spec(ExportFormat::Images(ImageFormat::Png), 16, 16);
    let dir = tempfile::tempdir().unwrap();
    let kept = |analyses: &Arc<ExportAnalyses>| {
        let span = frame::Span::of(comp, &setup);
        let drawn = Completed {
            folder: Folder::beside(dir.path()).unwrap(),
            paths: Vec::new(),
            document: doc.clone(),
            analyses: Some(analyses.clone()),
            span: frame::Span::of(comp, &setup),
            written: 2,
            settings: vec![],
            sources: sources(&doc, comp),
        };
        after.with(|| drawn.unchanged(&doc, comp, &span, &setup, &|| false))
    };
    assert_eq!((kept(&before), kept(&after)), (0, 2));
}

fn check(format: ExportFormat, ext: &str) {
    use lumit_core::model::{FootageItem, LayerKind, MediaRef};
    let (mut doc, child) = solid_doc(320, 240);
    let mut parent = doc.comp(child).unwrap().clone();
    let id = Uuid::now_v7();
    parent.id = id;
    parent.layers[0].id = Uuid::now_v7();
    parent.layers[0].kind = LayerKind::Precomp { comp: child };
    let dir = tempfile::tempdir().unwrap();
    let sound = matches!(
        format.video_codec(),
        Some(VideoCodec::H264 | VideoCodec::Vp9 | VideoCodec::Av1 | VideoCodec::ProRes422)
    );
    if sound {
        let file = lumit_media::index::tests_support::tone(dir.path()).unwrap();
        let item = Uuid::now_v7();
        Arc::make_mut(&mut doc)
            .items
            .push(ProjectItem::Footage(FootageItem {
                id: item,
                sequence: None,
                name: "test.flac".into(),
                media: MediaRef {
                    relative_path: String::new(),
                    absolute_path: file.to_string_lossy().into_owned(),
                    fingerprint: None,
                    extra: Default::default(),
                },
                extra: Default::default(),
                colour_space: None,
                source_layer: None,
                interpretation: Default::default(),
            }));
        let mut audio = parent.layers[0].clone();
        audio.id = Uuid::now_v7();
        audio.audio_only = true;
        audio.kind = LayerKind::Footage { item };
        audio.audio_gain_db = -60.0;
        parent.layers.push(audio);
    }
    Arc::make_mut(&mut doc)
        .items
        .push(ProjectItem::Composition(parent.into()));
    let mut revision = doc.clone();
    if let Some(ProjectItem::Composition(c)) = Arc::make_mut(&mut revision).item_mut(child) {
        Arc::make_mut(c).layers[0].out_point = CompTime(Rational::new(47, 30).unwrap());
    }
    if sound {
        if let Some(ProjectItem::Composition(c)) = Arc::make_mut(&mut revision).item_mut(id) {
            Arc::make_mut(c).layers[1].audio_gain_db = 0.0;
        }
    }
    let path = dir.path().join(format!("test.{ext}"));
    let mut setup = spec(format, 320, 240);
    setup.range = Some((0, 100));
    if format == ExportFormat::Images(ImageFormat::Exr) {
        setup.depth = BitDepth::Half;
    }
    setup.include_audio = sound;
    let jobs = crate::headless::AudioJobsBuilder::new().audio_jobs(&doc, doc.comp(id).unwrap());
    let handle = start(doc, id, jobs, path.clone(), setup);
    let mut revision = Some(revision);
    let mut previous = 0;
    let mut rewind = None;
    loop {
        match handle
            .events
            .recv_timeout(std::time::Duration::from_secs(60))
            .unwrap()
        {
            ExportEvent::Failed(msg) => panic!("{format:?}: {msg}"),
            ExportEvent::Done(_) => break,
            ExportEvent::Encoder(_) => {}
            ExportEvent::Progress { frame, total } => {
                if total == 0 {
                    continue;
                }
                if frame >= 65 {
                    if let Some(doc) = revision.take() {
                        handle.hold(true);
                        assert!(handle.resume_with(doc, None));
                    }
                }
                if frame < previous && rewind.is_none() {
                    rewind = Some(frame);
                }
                previous = frame;
            }
        }
    }
    assert!(
        matches!(rewind, Some(1..=47)),
        "{format:?} rewind {rewind:?}"
    );
    assert_eq!(previous, 100);
    if matches!(format, ExportFormat::Images(_)) {
        assert_eq!(rewind, Some(47));
        for n in 1..=100 {
            assert!(sequence_frame_path(&path, n).is_file());
        }
    } else {
        if sound {
            let buffer = lumit_media::audio::decode_all(&path, 48000).unwrap();
            assert!(
                buffer.frames().abs_diff(160000) < 2048,
                "{format:?} frames {}",
                buffer.frames()
            );
            assert!(
                buffer.samples[..48000].iter().any(|v| v.abs() > 0.005),
                "{format:?} missing audio edit in prefix"
            );
        }
        let index = lumit_media::index::build_frame_index(&path).unwrap();
        assert_eq!(index.frame_count(), 100);
        let mut decoder =
            lumit_media::decode::VideoDecoder::open_with(&path, index, false).unwrap();
        for n in 0..100 {
            let frame = decoder.frame_rgba(n, None).unwrap().narrowed();
            assert_eq!(
                frame.rgba[4 * (120 * 320 + 160)] > 128,
                n < 47,
                "{format:?} at {n}"
            );
        }
    }
}
