use super::*;
use lumit_core::model::LayerKind;
use lumit_media::encode::{sequence_frame_path, ImageFormat};

fn names(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|file| file.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn written(doc: &Arc<Document>, comp: Uuid, out: &std::path::Path, spec: ExportSpec) -> bool {
    let handle = start(Arc::clone(doc), comp, Vec::new(), out.to_path_buf(), spec);
    for event in handle.events.iter() {
        match event {
            ExportEvent::Done(_) => return true,
            ExportEvent::Failed(e) if e.starts_with("export renderer:") => {
                lumit_gpu::no_adapter();
                return false;
            }
            ExportEvent::Failed(e) => panic!("the export failed: {e}"),
            _ => {}
        }
    }
    panic!("the export ended without a word");
}

#[test]
fn a_still_is_written_under_the_name_it_was_given() {
    let (doc, comp) = solid_doc(32, 16);
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("shot.png");
    let other = sequence_frame_path(&out, 1);
    std::fs::write(&out, b"an earlier still").unwrap();
    std::fs::write(&other, b"someone else's").unwrap();
    let one = |format| ExportSpec {
        range: Some((3, 4)),
        ..spec(format, 32, 16)
    };
    if !written(&doc, comp, &out, one(ExportFormat::Still(ImageFormat::Png))) {
        return;
    }
    assert_eq!(names(dir.path()), ["shot.00001.png", "shot.png"]);
    assert_eq!(std::fs::read(&other).unwrap(), b"someone else's");
    let frames = dir.path().join("frames.png");
    assert!(written(
        &doc,
        comp,
        &frames,
        one(ExportFormat::Images(ImageFormat::Png))
    ));
    let drawn = std::fs::read(sequence_frame_path(&frames, 1)).unwrap();
    assert!(std::fs::read(&out).unwrap() == drawn);
}

#[test]
fn stems_alone_leave_the_file_they_are_named_after() {
    let (doc, id) = solid_doc(32, 16);
    let mut doc = Document::clone(&doc);
    let comp = doc.comp_mut(id).unwrap();
    for name in ["Music", "Speech"] {
        let mut bus = comp.layers[0].clone();
        bus.id = Uuid::now_v7();
        bus.name = name.into();
        bus.kind = LayerKind::Null;
        bus.audio_only = true;
        comp.layers.push(bus);
    }
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("cut.wav");
    std::fs::write(&out, b"the whole mix").unwrap();
    std::fs::write(dir.path().join("cut - Music.wav"), b"earlier").unwrap();
    let stems = ExportSpec {
        format: ExportFormat::Stems(AudioFormat::Wav),
        stems: true,
        range: Some((0, 30)),
        ..ExportSpec::default()
    };
    if !written(&Arc::new(doc), id, &out, stems) {
        return;
    }
    let there = ["cut - Music.wav", "cut - Speech.wav", "cut.wav"];
    assert_eq!(names(dir.path()), there);
    assert_eq!(std::fs::read(&out).unwrap(), b"the whole mix");
    for stem in &there[..2] {
        let sound = std::fs::read(dir.path().join(stem)).unwrap();
        assert!(sound.starts_with(b"RIFF") && sound.len() > 48_000, "{stem}");
    }
}
