use super::*;
use crate::export::container::{Container, Sound};
use lumit_core::interpretation::AlphaMode as Reading;
use lumit_core::model::{FootageItem, LayerKind, LinearColour, MediaRef, ProjectItem};
use lumit_media::encode::{sequence_frame_path, ImageFormat};
use std::path::Path;

const BLACK: Reading = Reading::Premultiplied { matte: [0; 3] };

fn over_green(doc: &Document, comp: Uuid) -> Document {
    let mut doc = Document::clone(doc);
    doc.comp_mut(comp).unwrap().background = LinearColour([0.05, 0.6, 0.1, 1.0]);
    doc
}

fn shown(doc: Document, comp: Uuid, dir: &Path) -> Option<[u8; 3]> {
    let path = dir.join("shown.png");
    let mut sp = spec(ExportFormat::Images(ImageFormat::Png), 64, 32);
    sp.range = Some((0, 1));
    run_now(&Arc::new(doc), comp, &path, &sp)?.unwrap();
    let [r, g, b, _] = super::alpha::first_pixel(&sequence_frame_path(&path, 1));
    Some([r, g, b])
}

fn placed(doc: &Document, comp: Uuid, file: &Path, still: bool, alpha: Reading) -> Document {
    let mut doc = over_green(doc, comp);
    let id = Uuid::now_v7();
    let mut interpretation = crate::source::imported_interpretation(file);
    interpretation.alpha = alpha;
    doc.items.push(ProjectItem::Footage(FootageItem {
        id,
        name: "Clip".into(),
        media: MediaRef {
            relative_path: String::new(),
            absolute_path: file.to_string_lossy().into_owned(),
            fingerprint: None,
            extra: Default::default(),
        },
        sequence: still.then(Default::default),
        source_layer: None,
        colour_space: None,
        extra: Default::default(),
        interpretation,
    }));
    let layer = &mut doc.comp_mut(comp).unwrap().layers[0];
    layer.kind = LayerKind::Footage { item: id };
    layer.transform.opacity = lumit_core::anim::Property::fixed(100.0);
    doc
}

#[test]
fn a_part_clear_picture_looks_the_same_once_brought_back() {
    let (doc, id) = solid_doc(64, 32);
    let mut faint = Document::clone(&doc);
    faint.comp_mut(id).unwrap().layers[0].transform.opacity =
        lumit_core::anim::Property::fixed(40.0);
    let dir = tempfile::tempdir().unwrap();
    let Some(want) = shown(over_green(&faint, id), id, dir.path()) else {
        return;
    };
    let close = |got: [u8; 3], name: &str| {
        eprintln!("{name}: {got:?}, drawn {want:?}");
        let off = got.iter().zip(want).map(|(a, b)| a.abs_diff(b)).max();
        assert!(off <= Some(4), "{name}: {got:?} {want:?}");
    };
    let faint = Arc::new(faint);
    let mkv = |codec| ExportFormat::video(codec, Container::Mkv, Sound::usual(codec)).unwrap();
    for (format, name) in [
        (ExportFormat::Video(VideoCodec::ProRes4444), "4444.mov"),
        (ExportFormat::Video(VideoCodec::ProRes4444Xq), "xq.mov"),
        (ExportFormat::Video(VideoCodec::QtAnimation), "rle.mov"),
        (ExportFormat::Video(VideoCodec::HapAlpha), "hap.mov"),
        (ExportFormat::Video(VideoCodec::Vp9), "vp9.webm"),
        (mkv(VideoCodec::Vp9), "vp9.mkv"),
        (mkv(VideoCodec::ProRes4444), "4444.mkv"),
        (ExportFormat::Video(VideoCodec::CineForm), "cfhd.mov"),
        (ExportFormat::Video(VideoCodec::Ffv1), "ffv1.mkv"),
        (ExportFormat::Video(VideoCodec::UtVideo), "ut.mov"),
        (ExportFormat::Video(VideoCodec::MagicYuv), "magic.mov"),
        (mkv(VideoCodec::Jpeg2000), "jp2.mkv"),
        (ExportFormat::Images(ImageFormat::Png), "image.png"),
        (ExportFormat::Images(ImageFormat::Tiff), "image.tiff"),
        (ExportFormat::Images(ImageFormat::Exr), "image.exr"),
        (ExportFormat::Still(ImageFormat::Png), "still.png"),
    ] {
        let path = dir.path().join(name);
        let mut sp = spec(format, 64, 32);
        sp.range = Some((0, 2));
        sp.channels = Channels::RgbAlpha;
        sp.metadata.set("title", "Alpha test");
        if name == "image.exr" {
            sp.depth = BitDepth::Half;
        }
        let run = matches!(format, ExportFormat::Images(_));
        let file = if run {
            sequence_frame_path(&path, 1)
        } else {
            path.clone()
        };
        for (mode, reading) in [
            (AlphaMode::Premultiplied, BLACK),
            (AlphaMode::Straight, Reading::Straight),
        ] {
            sp.alpha = mode;
            let wrote = run_now(&faint, id, &path, &sp).unwrap();
            if name == "hap.mov" && cfg!(target_os = "macos") && wrote.is_err() {
                eprintln!("skipped: this FFmpeg cannot write {name}");
                continue;
            }
            wrote.unwrap();
            let read = crate::source::imported_interpretation(&file).alpha;
            assert_eq!(read, reading, "{name}");
            let back = placed(&faint, id, &file, run, read);
            let label = format!("{name} {mode:?}");
            close(shown(back, id, dir.path()).unwrap(), &label);

            if run {
                let copy = dir.path().join(format!("renamed-{name}"));
                std::fs::copy(sequence_frame_path(&path, 2), &copy).unwrap();
                assert_eq!(crate::source::imported_interpretation(&copy).alpha, reading);
            }
        }
        sp.channels = Channels::Rgb;
        assert_eq!(crate::export_alpha::written(&sp), None);
    }
}

#[test]
fn a_premultiplied_movie_with_no_setting_reads_as_it_is_told_to() {
    let (doc, id) = solid_doc(64, 32);
    let mut faint = Document::clone(&doc);
    faint.comp_mut(id).unwrap().layers[0].transform.opacity =
        lumit_core::anim::Property::fixed(40.0);
    let dir = tempfile::tempdir().unwrap();
    let Some(want) = shown(over_green(&faint, id), id, dir.path()) else {
        return;
    };
    let path = dir.path().join("plain.mov");
    let mut sp = spec(ExportFormat::Video(VideoCodec::ProRes4444), 64, 32);
    sp.range = Some((0, 1));
    sp.channels = Channels::RgbAlpha;
    sp.alpha = AlphaMode::Premultiplied;
    sp.metadata.set("title", "Alpha test");
    run_now(&Arc::new(faint.clone()), id, &path, &sp)
        .unwrap()
        .unwrap();

    let mut bytes = std::fs::read(&path).unwrap();
    let find = |bytes: &[u8], want: &[u8]| bytes.windows(want.len()).position(|w| w == want);
    assert!(find(&bytes, b"\xa9nam").is_some());
    let at = find(&bytes, b"pre-multiplied").unwrap();
    bytes[at] = b'P';
    std::fs::write(&path, bytes).unwrap();
    let read = crate::source::imported_interpretation(&path).alpha;
    assert_eq!(read, Reading::Straight);

    let back = placed(&faint, id, &path, false, BLACK);
    let got = shown(back, id, dir.path()).unwrap();
    eprintln!("plain.mov read as Premultiplied: {got:?}, drawn {want:?}");
    let off = got.iter().zip(want).map(|(a, b)| a.abs_diff(b)).max();
    assert!(off <= Some(4), "{got:?} {want:?}");
}
