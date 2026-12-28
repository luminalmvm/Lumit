use super::*;
use lumit_core::model::{LinearColour, Swatch};
use lumit_core::palette::Palette;
use lumit_core::store::DocumentStore;

#[test]
fn palettes_come_back_with_the_project_and_an_older_file_opens_with_none() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("edit.lum");
    let store = DocumentStore::new(doc_with_item());
    let palettes = vec![Palette {
        id: Uuid::now_v7(),
        name: "Brand".into(),
        colours: vec![Swatch {
            colour: LinearColour([1.0, 0.5, 0.0, 1.0]),
            name: Some("Orange".into()),
            id: Some(Uuid::now_v7()),
        }],
        board: vec![lumit_core::palette::BoardRow {
            height: 1.0,
            widths: vec![1.0],
        }],
        extra: serde_json::Map::from_iter([("later".into(), true.into())]),
    }];
    let kept = store
        .commit(Op::SetProjectPalettes {
            palettes: palettes.clone(),
        })
        .unwrap();
    save(&kept, &path).unwrap();
    assert_eq!(open(&path).unwrap().0.palettes, palettes);

    let older = dir.path().join("older.lum");
    strip_document_key(&path, &older, "palettes");
    assert!(open(&older).unwrap().0.palettes.is_empty());
    let json = String::from_utf8(entry_bytes(&older, "project.json")).unwrap();
    assert!(!json.contains("palettes"));

    store.undo().unwrap();
    assert!(store.snapshot().palettes.is_empty());
}
