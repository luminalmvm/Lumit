#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_core::group::{order::GroupOrder, GroupPosition, LayerGroup};
use lumit_core::model::{Composition, Document, MatteChannel, MatteRef, ProjectItem};
use lumit_core::ops::{apply, Op, OpError};
use lumit_core::store::DocumentStore;
use lumit_project::{fixtures, open, save, JournalFile};
use std::io::Read;
use std::path::Path;
use uuid::Uuid;
use zip::ZipArchive;

fn legacy_file(path: &Path) {
    let mut doc = fixtures::stress_document(&fixtures::StressParams {
        comps: 1,
        layers_total: 2,
        biggest_comp_layers: 2,
        keyframes_total: 8,
        footage_items: 1,
    });
    let comp = doc
        .items
        .iter_mut()
        .find_map(|item| match item {
            ProjectItem::Composition(comp) => Some(std::sync::Arc::make_mut(comp)),
            _ => None,
        })
        .unwrap();
    let plate = comp.layers[1].id;
    comp.layers[0].parent = Some(plate);
    comp.layers[0].matte = Some(MatteRef {
        layer: plate,
        channel: MatteChannel::Alpha,
        inverted: false,
        source: Default::default(),
    });
    comp.groups.push(LayerGroup {
        id: Uuid::now_v7(),
        name: "Legacy group".into(),
        label: 0,
        position: None,
        pass_through: false,
        retime: None,
        members: vec![comp.layers[0].id],
        effects: Vec::new(),
    });
    save(&doc, path).unwrap();
}

fn grouped_comp(doc: &Document) -> &Composition {
    doc.items
        .iter()
        .find_map(|item| match item {
            ProjectItem::Composition(comp) if !comp.groups.is_empty() => Some(comp.as_ref()),
            _ => None,
        })
        .unwrap()
}

#[test]
fn legacy_group_order_survives_moves_history_and_reopening() {
    let tmp = tempfile::tempdir().unwrap();
    let legacy = tmp.path().join("legacy.lum");
    let legacy = match std::env::var_os("LUMIT_LEGACY_GROUP_FIXTURE") {
        Some(path) => path.into(),
        None => {
            legacy_file(&legacy);
            legacy
        }
    };
    let mut zip = ZipArchive::new(std::fs::File::open(&legacy).unwrap()).unwrap();
    let mut json = String::new();
    zip.by_name("project.json")
        .unwrap()
        .read_to_string(&mut json)
        .unwrap();
    let raw: Document = serde_json::from_str(&json).unwrap();
    let raw_comp = grouped_comp(&raw);
    let id = raw_comp.id;
    let legacy_group = &raw_comp.groups[0];
    assert!(legacy_group.position.is_none());

    let (mut migrated, _) = open(&legacy).unwrap();
    let current = migrated.comp(id).unwrap();
    assert_eq!(current.layers, raw_comp.layers);
    assert_eq!(current.groups[0].id, legacy_group.id);
    assert_eq!(current.groups[0].effects, legacy_group.effects);
    assert_eq!(current.groups[0].members, legacy_group.members);
    assert_eq!(
        current.groups[0].position,
        Some(GroupPosition {
            parent: None,
            index: 0
        })
    );
    let before = current.clone();
    lumit_project::forward_migrate(&mut migrated).unwrap();
    assert_eq!(migrated.comp(id).unwrap(), &before);

    let layer = before.layers[0].id;
    let group = legacy_group.id;
    let empty = Uuid::now_v7();
    let make = Op::GroupLayers {
        comp: id,
        index: 1,
        group: Box::new(LayerGroup {
            id: empty,
            name: "Empty".into(),
            label: 0,
            position: Some(GroupPosition {
                parent: None,
                index: 2,
            }),
            pass_through: false,
            retime: None,
            members: Vec::new(),
            effects: Vec::new(),
        }),
    };
    let store = DocumentStore::new(migrated.clone());
    let with_empty = store.commit(make.clone()).unwrap();
    let nested = Op::MoveGroupEntries {
        comp: id,
        entries: vec![group],
        position: GroupPosition {
            parent: Some(empty),
            index: 0,
        },
    };
    let moved = store.commit(nested.clone()).unwrap();
    let current = moved.comp(id).unwrap();
    assert_eq!(
        current.layers,
        [before.layers[1].clone(), before.layers[0].clone()]
    );
    assert_eq!(
        current.groups[0].position,
        Some(GroupPosition {
            parent: Some(empty),
            index: 0
        })
    );
    assert_eq!(
        GroupOrder::layer_members(current, empty).unwrap()[0].id,
        layer
    );
    assert_eq!(store.undo().unwrap().unwrap(), with_empty);
    assert_eq!(store.redo().unwrap().unwrap(), moved);

    assert_eq!(
        store.commit(Op::MoveGroupEntries {
            comp: id,
            entries: vec![empty],
            position: GroupPosition {
                parent: Some(group),
                index: 0
            },
        }),
        Err(OpError::InvalidGroup)
    );
    let dissolved = store
        .commit(Op::UngroupLayers {
            comp: id,
            group: empty,
        })
        .unwrap();
    assert_eq!(dissolved.comp(id).unwrap().layers, current.layers);
    assert_eq!(store.undo().unwrap().unwrap(), moved);

    let extract = Op::MoveGroupEntries {
        comp: id,
        entries: vec![layer],
        position: GroupPosition {
            parent: None,
            index: 0,
        },
    };
    let extracted = store.commit(extract.clone()).unwrap();
    let current = extracted.comp(id).unwrap();
    assert_eq!(current.layers, before.layers);
    assert!(current.groups[0].members.is_empty());
    assert!(GroupOrder::layer_members(current, empty)
        .unwrap()
        .is_empty());
    assert_eq!(store.undo().unwrap().unwrap(), moved);
    assert_eq!(store.redo().unwrap().unwrap(), extracted);

    let saved = tmp.path().join("reopen.lum");
    save(&extracted, &saved).unwrap();
    let (reopened, manifest) = open(&saved).unwrap();
    assert_eq!(reopened.comp(id), extracted.comp(id));
    assert_eq!(manifest.schema_version, lumit_project::SCHEMA_VERSION);
    assert_eq!(manifest.min_reader, lumit_project::SCHEMA_VERSION);

    let journal = JournalFile::at_path(tmp.path().join("group-edits.journal"));
    for edit in [make, nested, extract] {
        journal.append(&edit).unwrap();
    }
    for edit in journal.read().unwrap() {
        apply(&mut migrated, &edit).unwrap();
    }
    assert_eq!(migrated.comp(id), reopened.comp(id));
}
