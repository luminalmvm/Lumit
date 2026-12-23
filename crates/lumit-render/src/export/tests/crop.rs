use super::*;

#[test]
fn a_crop_decides_the_exported_frame_size() {
    let (doc, comp) = solid_doc(64, 32);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cropped.png");
    let mut sp = spec(
        ExportFormat::Images(lumit_media::encode::ImageFormat::Png),
        64,
        32,
    );
    sp.range = Some((0, 1));
    sp.crop = Crop {
        top: 4,
        left: 8,
        bottom: 4,
        right: 8,
    };
    let Some(result) = run_now(&doc, comp, &path, &sp) else {
        return;
    };
    result.expect("export runs");
    let frame = lumit_media::encode::sequence_frame_path(&path, 1);
    let probe = lumit_media::probe::probe(&frame).unwrap();
    let video = probe.video.expect("a still is a one-frame video");
    assert_eq!(
        (video.width, video.height),
        (48, 24),
        "64−8−8 by 32−4−4, in composition pixels"
    );
}
