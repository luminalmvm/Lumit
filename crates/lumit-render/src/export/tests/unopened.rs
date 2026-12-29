use super::*;
use lumit_core::model::{FootageItem, LayerKind, MediaRef};

#[test]
fn an_export_stops_at_a_model_only_an_addon_opens() {
    if lumit_scene::blender::find().is_some() {
        eprintln!("there is a converter on this machine, nothing checked");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let blend = dir.path().join("cube.blend");
    std::fs::write(&blend, b"BLENDER-v502").unwrap();
    let out = dir.path().join("out.mp4");
    let sp = ExportSpec {
        range: Some((0, 2)),
        ..spec(ExportFormat::Video(VideoCodec::H264), 64, 32)
    };
    let written = |visible: bool| {
        let (doc, comp_id) = solid_doc(64, 32);
        let mut doc = Document::clone(&doc);
        let item = Uuid::now_v7();
        for held in &mut doc.items {
            if let ProjectItem::Composition(comp) = held {
                let comp = Arc::make_mut(comp);
                let mut model = comp.layers[0].clone();
                model.id = Uuid::now_v7();
                model.switches.visible = visible;
                model.kind = LayerKind::Model {
                    item,
                    settings: Default::default(),
                };
                comp.layers.insert(0, model);
            }
        }
        doc.items.push(ProjectItem::Footage(FootageItem {
            id: item,
            name: "cube.blend".into(),
            media: MediaRef {
                relative_path: String::new(),
                absolute_path: blend.to_string_lossy().into_owned(),
                fingerprint: None,
                extra: serde_json::Map::new(),
            },
            sequence: None,
            extra: serde_json::Map::new(),
            colour_space: None,
            source_layer: None,
            interpretation: Default::default(),
        }));
        run_now(&Arc::new(doc), comp_id, &out, &sp)
    };
    let Some(shown) = written(true) else {
        return;
    };
    let why = shown.expect_err("the model can't be drawn");
    assert_eq!(why, "an addon this project needs is not installed");
    assert_eq!(written(false), Some(Ok(())), "nothing draws it");
}
