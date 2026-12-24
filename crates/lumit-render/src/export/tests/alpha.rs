use super::*;
use lumit_core::model::LinearColour;
use lumit_media::decode::VideoDecoder;
use lumit_media::encode::{sequence_frame_path, ImageFormat};

fn first_pixel(path: &std::path::Path) -> [u8; 4] {
    let index = lumit_media::index::build_frame_index(path).unwrap();
    let mut decoder = VideoDecoder::open_with(path, index, false).unwrap();
    decoder.frame_rgba(0, None).unwrap().rgba[..4]
        .try_into()
        .unwrap()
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
