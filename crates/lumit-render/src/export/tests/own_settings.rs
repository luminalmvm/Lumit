use super::*;
use lumit_core::model::{BlendMode, LinearColour};
use lumit_media::encode::{sequence_frame_path, ImageFormat, VideoCodec};
use outputs::AlsoWrite;

const PNG: ExportFormat = ExportFormat::Images(ImageFormat::Png);

fn scene() -> (Arc<Document>, Uuid) {
    let (doc, comp) = gradient_doc(64, 32);
    let mut doc = Document::clone(&doc);
    let scene = doc.comp_mut(comp).unwrap();
    scene.background = LinearColour([0.5, 0.2, 0.1, 1.0]);
    scene.layers[0].blend = BlendMode::Multiply;
    scene.layers[0].transform.opacity = lumit_core::anim::Property::fixed(60.0);
    (Arc::new(doc), comp)
}

fn frames(path: &std::path::Path) -> Vec<Vec<u8>> {
    let index = lumit_media::index::build_frame_index(path).unwrap();
    let mut decoder = lumit_media::decode::VideoDecoder::open_with(path, index, false).unwrap();
    (0..decoder.frame_count())
        .map(|n| decoder.frame_rgba(n, None).unwrap().rgba.to_vec())
        .collect()
}

#[test]
fn a_file_with_settings_of_its_own_is_the_one_it_makes_alone() {
    let (doc, comp) = scene();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shot.mov");
    let of = |format, w, h| ExportSpec {
        range: Some((0, 3)),
        ..spec(format, w, h)
    };
    let mut lead = of(ExportFormat::Video(VideoCodec::ProRes422), 64, 32);
    let clear = ExportSpec {
        channels: Channels::RgbAlpha,
        depth: BitDepth::Sixteen,
        ..of(PNG, 32, 16)
    };
    let tall = ExportSpec {
        fill: true,
        colour_space: ColourSpace::DisplayP3,
        ..of(ExportFormat::Video(VideoCodec::ProRes4444), 18, 32)
    };
    let deep = ExportSpec {
        depth: BitDepth::Half,
        crop: Crop {
            left: 8,
            ..Crop::NONE
        },
        target: None,
        ..of(ExportFormat::Images(ImageFormat::Exr), 64, 32)
    };
    let own = [("_clear", clear), ("_tall", tall), ("_deep", deep)];
    lead.also = own
        .iter()
        .map(|(suffix, own)| AlsoWrite {
            format: own.format,
            suffix: (*suffix).into(),
            own: Some(own.clone()),
        })
        .collect();
    let Some(result) = run_now(&doc, comp, &path, &lead) else {
        return;
    };
    result.expect("every file is written");
    let alone_dir = dir.path().join("alone");
    std::fs::create_dir(&alone_dir).unwrap();
    let also = std::mem::take(&mut lead.also);
    run_now(&doc, comp, &alone_dir.join("shot.mov"), &lead)
        .unwrap()
        .unwrap();
    assert!(frames(&path) == frames(&alone_dir.join("shot.mov")));
    for also in also {
        let beside = outputs::path_for(&path, &also);
        let alone = outputs::path_for(&alone_dir.join("shot.mov"), &also);
        let own = also.own.unwrap();
        run_now(&doc, comp, &alone, &own).unwrap().unwrap();
        if let ExportFormat::Video(_) = own.format {
            assert!(frames(&beside) == frames(&alone), "{beside:?}");
            continue;
        }
        for n in 1..=3 {
            let read = |path| std::fs::read(sequence_frame_path(path, n)).unwrap();
            assert!(read(&beside) == read(&alone), "{beside:?} {n}");
        }
    }
}

#[test]
fn a_file_beside_another_takes_its_frames_and_sound() {
    let lead = ExportSpec {
        range: Some((0, 3)),
        audio_rate: 44_100,
        ..spec(ExportFormat::Video(VideoCodec::H264), 64, 32)
    };
    let beside = |own: &ExportSpec| {
        let also = AlsoWrite {
            format: own.format,
            suffix: String::new(),
            own: Some(own.clone()),
        };
        outputs::spec_for(&lead, &also)
    };
    let own = ExportSpec {
        target: Some((20, 40)),
        bitrate: Bitrate::EncoderDefault,
        colour_space: ColourSpace::Rec2020,
        ..lead.clone()
    };
    assert!(beside(&own) == own && outputs::from_one_render(&lead, &own));
    let config = ColourSpace::from_stored_name("ACES");
    for apart in [
        ExportSpec {
            fps: Some(12.0),
            ..own.clone()
        },
        ExportSpec {
            range: Some((1, 4)),
            ..own.clone()
        },
        ExportSpec {
            audio_rate: 48_000,
            ..own.clone()
        },
        ExportSpec {
            colour_space: config,
            ..own.clone()
        },
    ] {
        assert!(!outputs::from_one_render(&lead, &apart));
        assert!(outputs::from_one_render(&lead, &beside(&apart)));
    }
    assert!(!outputs::from_one_render(
        &lead,
        &ExportSpec {
            format: ExportFormat::Gif,
            ..lead.clone()
        }
    ));
}

#[test]
fn filling_a_frame_leaves_no_bars() {
    let cut = |crop: Crop, to| {
        let cut = crop.filling((1920, 1080), to);
        (cut.left, cut.top, cut.output_size(1920, 1080))
    };
    assert_eq!(cut(Crop::NONE, (1080, 1920)), (656, 0, (608, 1080)));
    assert_eq!(cut(Crop::NONE, (1920, 800)), (0, 140, (1920, 800)));
    assert_eq!(cut(Crop::NONE, (640, 360)), (0, 0, (1920, 1080)));
    let left = Crop {
        right: 960,
        ..Crop::NONE
    };
    assert_eq!(cut(left, (100, 100)), (0, 60, (960, 960)));

    let (doc, comp) = solid_doc(64, 32);
    let comp = doc.comp(comp).unwrap();
    let px = [200u8, 100, 50, 255].repeat(64 * 32);
    for (fill, corner) in [(false, [0, 0, 0, 255]), (true, [200, 100, 50, 255])] {
        for size in [(18, 32), (64, 10), (31, 77)] {
            let spec = ExportSpec {
                fill,
                ..spec(PNG, size.0, size.1)
            };
            let out = frame::Pack::new(&spec, comp, size).frame(px.clone());
            assert_eq!(out[..4], corner, "{size:?}");
            assert_eq!(out[out.len() - 4..], corner, "{size:?}");
        }
    }
}
