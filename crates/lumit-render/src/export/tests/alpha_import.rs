use super::*;
use lumit_media::encode::{sequence_frame_path, ImageFormat};

#[test]
fn export_alpha_round_trip() {
    use lumit_core::interpretation::AlphaMode as Reading;
    use lumit_core::model::{FootageItem, MediaRef};
    let (doc, id) = solid_doc(64, 32);
    let dir = tempfile::tempdir().unwrap();
    let formats = [
        (ExportFormat::Video(VideoCodec::ProRes4444), "4444.mov"),
        (ExportFormat::Video(VideoCodec::ProRes4444Xq), "xq.mov"),
        (
            ExportFormat::Video(VideoCodec::QtAnimation),
            "animation.mov",
        ),
        (ExportFormat::Video(VideoCodec::Vp9), "vp9.webm"),
        (ExportFormat::Images(ImageFormat::Png), "image.png"),
        (ExportFormat::Images(ImageFormat::Tiff), "image.tiff"),
        (ExportFormat::Images(ImageFormat::Exr), "image.exr"),
    ];
    for (format, name) in formats {
        let path = dir.path().join(name);
        let mut sp = spec(format, 64, 32);
        sp.range = Some((0, 2));
        sp.channels = Channels::RgbAlpha;
        sp.metadata.set("title", "Alpha test");
        if name == "image.exr" {
            sp.depth = BitDepth::Half;
        }
        for mode in [AlphaMode::Premultiplied, AlphaMode::Straight] {
            sp.alpha = mode;
            let Some(result) = run_now(&doc, id, &path, &sp) else {
                return;
            };
            result.unwrap_or_else(|e| panic!("{name} {mode:?}: {e}"));
            let still = matches!(format, ExportFormat::Images(_));
            let file = if still {
                sequence_frame_path(&path, 1)
            } else {
                path.clone()
            };
            let mut item = FootageItem {
                id: Uuid::now_v7(),
                name: name.into(),
                media: MediaRef {
                    relative_path: name.into(),
                    absolute_path: file.to_string_lossy().into_owned(),
                    fingerprint: lumit_project::fingerprint_path(&file).ok(),
                    extra: Default::default(),
                },
                sequence: still.then(Default::default),
                source_layer: None,
                colour_space: None,
                extra: Default::default(),
                interpretation: Default::default(),
            };
            assert_eq!(
                crate::export_alpha::detected(&file, item.media.fingerprint.as_ref()),
                Some(mode),
                "{name}"
            );
            crate::export_alpha::on_import(&mut item);
            assert_eq!(
                crate::source::associated_movie(&item),
                mode == AlphaMode::Premultiplied,
                "{name}"
            );
            item.interpretation.alpha = Reading::Straight;
            assert!(!crate::source::associated_movie(&item));
            if still {
                assert!(!lumit_project::alpha_record::record(&file).unwrap().exists());
                let copy = dir.path().join(format!("renamed-{name}"));
                std::fs::copy(sequence_frame_path(&path, 2), &copy).unwrap();
                assert_eq!(crate::export_alpha::detected(&copy, None), Some(mode));
                std::fs::write(&file, b"replacement").unwrap();
                let fp = lumit_project::fingerprint_path(&file).unwrap();
                assert_eq!(crate::export_alpha::detected(&file, Some(&fp)), None);
            }
        }
    }
}

#[test]
fn export_alpha_without_a_lumit_tag_leaves_the_default_alone() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("old.mov");
    std::fs::write(&path, b"not a movie").unwrap();
    assert_eq!(crate::export_alpha::detected(&path, None), None);
    let mut sp = spec(ExportFormat::Video(VideoCodec::ProRes4444), 64, 32);
    sp.metadata.set(lumit_media::encode::ALPHA_TAG, "unknown");
    assert_eq!(
        crate::export_alpha::metadata(&sp).get(lumit_media::encode::ALPHA_TAG),
        None
    );
    for f in [ExportFormat::Gif, ExportFormat::Webp { lossless: true }] {
        sp.format = f;
        sp.channels = Channels::RgbAlpha;
        assert_eq!(
            crate::export_alpha::metadata(&sp).get(lumit_media::encode::ALPHA_TAG),
            None
        );
    }
}
