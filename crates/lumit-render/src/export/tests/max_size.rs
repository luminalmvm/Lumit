use super::*;
use lumit_core::model::EffectValue;
use outputs::AlsoWrite;

const H264: ExportFormat = ExportFormat::Video(VideoCodec::H264);

fn at_most(bytes: u64) -> Bitrate {
    Bitrate::MaxSize { bytes, aim: bytes }
}

fn rate(spec: &ExportSpec) -> i64 {
    match spec.bitrate {
        Bitrate::Manual { target_bps, .. } => target_bps,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_size_becomes_the_bit_rate_that_fits_it() {
    let hd = (1920, 1080);
    let of = |bytes, seconds: usize| {
        ExportSpec {
            bitrate: at_most(bytes),
            include_audio: true,
            audio_bit_rate: 192_000,
            ..spec(H264, 1920, 1080)
        }
        .fitted(hd, 30.0, seconds * 30)
    };
    let minute = of(20_000_000, 60).unwrap();
    assert_eq!(minute.audio_bit_rate, 192_000);
    let whole = (rate(&minute) + 192_000) as f64 * 60.0 / 8.0;
    assert!(whole > 19_000_000.0 && whole < 19_400_000.0, "{whole}");

    let long = of(20_000_000, 600).unwrap();
    assert!(long.audio_bit_rate < 192_000 && rate(&long) >= long.audio_bit_rate);
    assert_eq!(of(2_000_000, 600).unwrap_err(), "Could not fit in 2 MB");

    let short = of(1_000_000_000, 5).unwrap();
    let auto = auto_bitrate(1920, 1080, 30.0, VideoCodec::H264).0;
    assert_eq!(rate(&short), auto * 4);
}

#[test]
fn no_file_is_larger_than_its_max_size() {
    let (doc, comp) = solid_doc(320, 180);
    let mut doc = Document::clone(&doc);
    let mut noise = lumit_core::fx::builtins::instantiate("noise").unwrap();
    for p in noise.params.iter_mut().filter(|p| p.id == "amount") {
        p.value = EffectValue::Float(lumit_core::anim::Property::fixed(100.0));
    }
    doc.comp_mut(comp).unwrap().layers[0].effects.push(noise);
    let doc = Arc::new(doc);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("busy.mp4");
    let one = |bytes| ExportSpec {
        bitrate: at_most(bytes),
        range: Some((0, 40)),
        ..spec(H264, 320, 180)
    };
    let small = AlsoWrite {
        format: H264,
        suffix: "_small".into(),
        own: Some(one(240_000)),
    };
    let lead = ExportSpec {
        also: vec![small.clone()],
        ..one(720_000)
    };
    let handle = start(doc, comp, Vec::new(), path.clone(), lead);
    let ended = handle.events.iter().find_map(|event| match event {
        ExportEvent::Done(_) => Some(Ok(())),
        ExportEvent::Failed(why) => Some(Err(why)),
        _ => None,
    });
    match ended.unwrap() {
        Err(why) if why.starts_with("export renderer:") => return lumit_gpu::no_adapter(),
        ended => ended.unwrap(),
    }
    let files = [
        (path.clone(), 720_000),
        (outputs::path_for(&path, &small), 240_000),
    ];
    for (file, most) in files {
        let size = std::fs::metadata(&file).unwrap().len();
        assert!(size <= most && size > most / 4, "{file:?}: {size}");
        let index = lumit_media::index::build_frame_index(&file).unwrap();
        assert_eq!(index.frame_count(), 40);
    }
}
