use super::*;
use lumit_core::model::LinearColour;
use lumit_media::decode::VideoDecoder;
use lumit_media::encode::{sequence_frame_path, ImageFormat};

pub(super) fn first_pixel(path: &std::path::Path) -> [u8; 4] {
    let index = lumit_media::index::build_frame_index(path).unwrap();
    let mut decoder = VideoDecoder::open_with(path, index, false).unwrap();
    let out = decoder.frame_rgba(0, None).unwrap();
    match out.format {
        lumit_media::decode::PixelFormat::Srgb16 => [1, 3, 5, 7].map(|at| out.rgba[at]),
        _ => out.rgba[..4].try_into().unwrap(),
    }
}

#[test]
fn only_a_file_with_alpha_leaves_the_background_out() {
    let (doc, comp) = solid_doc(64, 32);
    let mut doc = Document::clone(&doc);
    let scene = doc.comp_mut(comp).unwrap();
    scene.background = LinearColour([0.5, 0.5, 0.5, 1.0]);
    scene.layers[0].switches.visible = false;
    let doc = Arc::new(doc);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shot.png");
    let mut sp = spec(ExportFormat::Images(ImageFormat::Png), 64, 32);
    sp.range = Some((0, 2));
    sp.channels = Channels::RgbAlpha;
    sp.also = vec![outputs::AlsoWrite {
        format: ExportFormat::Video(VideoCodec::H264),
        suffix: String::new(),
        own: None,
    }];
    let Some(result) = run_now(&doc, comp, &path, &sp) else {
        return;
    };
    result.expect("export runs");
    assert_eq!(first_pixel(&sequence_frame_path(&path, 1)), [0; 4]);
    let [r, _, _, a] = first_pixel(&dir.path().join("shot.mp4"));
    assert!(r > 160 && a == 255, "{r} {a}");

    sp.channels = Channels::Rgb;
    sp.also.clear();
    run_now(&doc, comp, &path, &sp).unwrap().unwrap();
    let [r, _, _, a] = first_pixel(&sequence_frame_path(&path, 1));
    assert!(r > 160 && a == 255, "{r} {a}");
}

#[test]
fn a_file_with_alpha_has_no_bars_at_another_shape() {
    let (doc, comp) = solid_doc(64, 32);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shot.png");
    let mut sp = spec(ExportFormat::Images(ImageFormat::Png), 64, 32);
    sp.range = Some((0, 1));
    sp.target = Some((64, 64));
    for (channels, bar) in [
        (Channels::RgbAlpha, [0; 4]),
        (Channels::Rgb, [0, 0, 0, 255]),
    ] {
        sp.channels = channels;
        let Some(result) = run_now(&doc, comp, &path, &sp) else {
            return;
        };
        result.expect("export runs");
        assert_eq!(first_pixel(&sequence_frame_path(&path, 1)), bar);
    }
}

#[test]
fn a_part_clear_layer_keeps_its_colour_in_a_file() {
    let (doc, comp) = solid_doc(64, 32);
    let mut faint = Document::clone(&doc);
    faint.comp_mut(comp).unwrap().layers[0].transform.opacity =
        lumit_core::anim::Property::fixed(25.0);
    let faint = Arc::new(faint);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shot.png");
    let mut sp = spec(ExportFormat::Images(ImageFormat::Png), 64, 32);
    sp.range = Some((0, 1));
    sp.channels = Channels::RgbAlpha;
    for depth in [BitDepth::Eight, BitDepth::Sixteen] {
        sp.depth = depth;
        let mut seen = Vec::new();
        for (doc, alpha) in [
            (&doc, AlphaMode::Straight),
            (&faint, AlphaMode::Straight),
            (&faint, AlphaMode::Premultiplied),
        ] {
            sp.alpha = alpha;
            let Some(result) = run_now(doc, comp, &path, &sp) else {
                return;
            };
            result.expect("export runs");
            seen.push(first_pixel(&sequence_frame_path(&path, 1)).map(f64::from));
        }
        let [solid, straight, covered] = seen[..] else {
            panic!("three files");
        };
        assert!((straight[3] - 64.0).abs() <= 1.0);
        for ((solid, straight), covered) in solid.iter().zip(straight).zip(covered).take(3) {
            assert!((straight - solid).abs() <= 4.0, "{seen:?}");
            assert!((covered - solid / 4.0).abs() <= 1.5, "{seen:?}");
        }
    }
}
