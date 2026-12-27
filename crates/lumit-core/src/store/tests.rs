mod cameras;
mod edits;
mod history_steps;
use super::*;
use crate::model::*;
use crate::ops::Op;
use crate::time::{CompTime, Duration, FrameRate, Rational};
use uuid::Uuid;

mod change_observer;
mod list_history;
mod reshape;
mod shared_project;
mod spare_documents;
mod staged_edits;
mod transcription;

/// **The arrangement is carried, not edited**. Moving a panel is not
/// work done to the project, so recording it must not put a step on the undo
/// stack — Ctrl-Z after a save would otherwise rearrange the window — and
/// must not move the revision, which is what tells the shell the project has
/// unsaved changes.
#[test]
fn recording_the_arrangement_is_neither_undoable_nor_a_change() {
    let store = DocumentStore::new(Document::new());
    store
        .commit(Op::SetCacheLocation {
            location: Some(CacheLocation::BesideProject),
        })
        .unwrap();
    let revision = store.revision();

    store.set_ui_state(Some(serde_json::json!({ "dock": "whatever" })));
    assert_eq!(
        store.snapshot().ui_state,
        Some(serde_json::json!({ "dock": "whatever" }))
    );
    assert_eq!(revision, store.revision(), "not a change to the document");

    store.undo().unwrap();
    assert_eq!(
        store.snapshot().ui_state,
        Some(serde_json::json!({ "dock": "whatever" })),
        "undo reaches the edit before it, not the arrangement"
    );
    assert!(store.snapshot().cache_location.is_none());
}

#[test]
fn a_folder_can_be_made_inside_another() {
    let store = DocumentStore::new(Document::new());
    let (outer, ops) = crate::ops::new_folder_ops(&store.snapshot(), "Shoots", None);
    store.commit(Op::Batch { ops }).unwrap();
    let (inner, ops) = crate::ops::new_folder_ops(&store.snapshot(), "Day one", Some(outer));
    store.commit(Op::Batch { ops }).unwrap();

    assert_eq!(
        store.snapshot().folder(outer).unwrap().children,
        vec![inner],
        "the new folder is filed inside its parent"
    );
    assert!(!store.snapshot().root_items().contains(&inner));

    store.undo().unwrap();
    assert!(store.snapshot().folder(inner).is_none());
    assert!(
        store.snapshot().folder(outer).unwrap().children.is_empty(),
        "undoing takes the filing back with the folder"
    );
}

fn loose_item(store: &DocumentStore) -> Uuid {
    let id = Uuid::now_v7();
    store
        .commit(Op::AddItem {
            index: store.snapshot().items.len(),
            item: Box::new(ProjectItem::Solid(SolidDef {
                id,
                name: "White solid".into(),
                colour: LinearColour([1.0, 1.0, 1.0, 1.0]),
                width: 1920,
                height: 1080,
                extra: serde_json::Map::new(),
            })),
        })
        .unwrap();
    id
}

fn make_folder(store: &DocumentStore, name: &str) -> Uuid {
    let (id, ops) = crate::ops::new_folder_ops(&store.snapshot(), name, None);
    store.commit(Op::Batch { ops }).unwrap();
    id
}

/// Filing an item into a folder, and refiling it from one folder into
/// another: the panel's drag onto a folder row, and its **Move to
/// folder** menu. Both are one undo step, and a refile takes the item out
/// of its old folder in the same step it lands in the new one — an item
/// listed by two folders at once would draw twice in the panel.
#[test]
fn filing_an_item_into_a_folder_is_one_undoable_step() {
    let store = DocumentStore::new(Document::new());
    let footage = make_folder(&store, "Footage");
    let audio = make_folder(&store, "Audio");
    let item = loose_item(&store);

    let ops = crate::ops::move_to_folder_ops(&store.snapshot(), item, footage)
        .expect("a real item into a real folder");
    store.commit(Op::Batch { ops }).unwrap();
    assert_eq!(
        store.snapshot().folder(footage).unwrap().children,
        vec![item]
    );
    assert!(!store.snapshot().root_items().contains(&item));

    let ops = crate::ops::move_to_folder_ops(&store.snapshot(), item, audio)
        .expect("refiling is the same call");
    store.commit(Op::Batch { ops }).unwrap();
    assert_eq!(store.snapshot().folder(audio).unwrap().children, vec![item]);
    assert!(
        store
            .snapshot()
            .folder(footage)
            .unwrap()
            .children
            .is_empty(),
        "it leaves the old folder in the same step it joins the new one"
    );

    store.undo().unwrap();
    assert_eq!(
        store.snapshot().folder(footage).unwrap().children,
        vec![item],
        "one undo takes the whole refile back, both folders together"
    );
    store.undo().unwrap();
    assert!(store.snapshot().root_items().contains(&item));
}

/// The three refusals: an unknown folder, a folder into itself, and a
/// folder into its own descendant — that last one would take the whole
/// branch off the panel root with nothing left to drag it back by.
#[test]
fn a_folder_cannot_be_filed_inside_itself_or_its_own_descendant() {
    let store = DocumentStore::new(Document::new());
    let outer = make_folder(&store, "Shoots");
    let (inner, ops) = crate::ops::new_folder_ops(&store.snapshot(), "Day one", Some(outer));
    store.commit(Op::Batch { ops }).unwrap();
    let (deep, ops) = crate::ops::new_folder_ops(&store.snapshot(), "Camera A", Some(inner));
    store.commit(Op::Batch { ops }).unwrap();
    let doc = store.snapshot();

    assert_eq!(crate::ops::move_to_folder_ops(&doc, outer, outer), None);
    assert_eq!(crate::ops::move_to_folder_ops(&doc, outer, inner), None);
    assert_eq!(
        crate::ops::move_to_folder_ops(&doc, outer, deep),
        None,
        "a descendant however far down is still a descendant"
    );
    assert_eq!(
        crate::ops::move_to_folder_ops(&doc, outer, Uuid::now_v7()),
        None,
        "no folder by that id"
    );
    assert_eq!(
        crate::ops::move_to_folder_ops(&doc, Uuid::now_v7(), outer),
        None,
        "no item by that id"
    );
    assert_eq!(
        crate::ops::move_to_folder_ops(&doc, inner, deep),
        None,
        "the branch below the moved folder counts too"
    );
    assert!(
        crate::ops::move_to_folder_ops(&doc, deep, outer).is_some(),
        "the other direction is an ordinary move"
    );
}

/// **Attaching, switching and detaching a proxy are ordinary undoable
/// edits**: one step each, each its own inverse, and detaching
/// leaves the document exactly as it was found so a project whose proxies
/// have all gone writes no line for them again.
#[test]
fn a_proxy_is_attached_switched_and_detached_in_one_step_each() {
    use crate::model::{FootageItem, MediaRef, ProxyRef};

    let store = DocumentStore::new(Document::new());
    let id = Uuid::now_v7();
    store
        .commit(Op::AddItem {
            index: 0,
            item: Box::new(ProjectItem::Footage(FootageItem {
                sequence: None,
                id,
                name: "shot".into(),
                media: MediaRef {
                    relative_path: "shot.mp4".into(),
                    absolute_path: "/media/shot.mp4".into(),
                    fingerprint: None,
                    extra: serde_json::Map::new(),
                },
                extra: serde_json::Map::new(),
                colour_space: None,
                source_layer: None,
                interpretation: Default::default(),
            })),
        })
        .unwrap();
    let proxy = |path: &str| {
        Box::new(ProxyRef {
            media: MediaRef {
                relative_path: path.into(),
                absolute_path: format!("/media/{path}"),
                fingerprint: None,
                extra: serde_json::Map::new(),
            },
            enabled: true,
            extra: serde_json::Map::new(),
        })
    };

    assert!(store.snapshot().proxy(id).is_none());
    assert!(
        store.snapshot().use_proxies,
        "a new project is ready to use proxies the moment one is made"
    );

    store
        .commit(Op::SetItemProxy {
            id,
            proxy: Some(proxy("shot_proxy.mov")),
        })
        .unwrap();
    assert_eq!(
        store
            .snapshot()
            .proxy_in_use(id)
            .map(|m| m.relative_path.clone()),
        Some("shot_proxy.mov".to_string())
    );

    store
        .commit(Op::SetItemUseProxy {
            id,
            use_proxy: false,
        })
        .unwrap();
    assert!(store.snapshot().proxy(id).is_some(), "still attached");
    assert!(store.snapshot().proxy_in_use(id).is_none(), "but not read");

    store
        .commit(Op::SetItemUseProxy {
            id,
            use_proxy: true,
        })
        .unwrap();
    store
        .commit(Op::SetUseProxies { use_proxies: false })
        .unwrap();
    assert!(store.snapshot().proxy_in_use(id).is_none());
    store.undo().unwrap();
    assert!(store.snapshot().proxy_in_use(id).is_some());

    store
        .commit(Op::SetItemProxy {
            id,
            proxy: Some(proxy("other_proxy.mov")),
        })
        .unwrap();
    assert_eq!(
        store
            .snapshot()
            .proxy_in_use(id)
            .map(|m| m.relative_path.clone()),
        Some("other_proxy.mov".to_string())
    );
    store.undo().unwrap();
    assert_eq!(
        store
            .snapshot()
            .proxy_in_use(id)
            .map(|m| m.relative_path.clone()),
        Some("shot_proxy.mov".to_string())
    );

    store.commit(Op::SetItemProxy { id, proxy: None }).unwrap();
    assert!(store.snapshot().proxies.is_empty());
    assert!(
        !json(&store.snapshot()).contains("proxies"),
        "a project with none writes no line for them"
    );
    store.undo().unwrap();
    assert!(store.snapshot().proxy(id).is_some(), "undo re-attaches");

    // And the proxy survives the item being deleted and undeleted, exactly
    // as a colour tag does — the entry outlives the item on purpose.
    store.commit(Op::RemoveItem { id }).unwrap();
    store.undo().unwrap();
    assert!(store.snapshot().proxy(id).is_some());
}

fn t(n: i64, d: i64) -> CompTime {
    CompTime(Rational::new(n, d).unwrap())
}

fn test_comp() -> Composition {
    Composition {
        graph: None,
        master_volume_db: 0.0,
        master_keys: None,
        master_automation: Default::default(),
        loudness_target: None,
        lighting: Default::default(),
        blending: Default::default(),
        sound_mix: false,
        groups: Vec::new(),
        beat_grid: None,
        id: Uuid::now_v7(),
        name: "Comp 1".into(),
        width: 1920,
        height: 1080,
        frame_rate: FrameRate::new(60, 1).unwrap(),
        duration: Duration(Rational::new(30, 1).unwrap()),
        background: LinearColour::BLACK,
        work_area: None,
        layers: Vec::new(),
        markers: Vec::new(),
        motion_blur: Default::default(),
        extra: serde_json::Map::new(),
    }
}

fn test_layer(item: Uuid) -> Layer {
    Layer {
        graph: Default::default(),
        markers: Vec::new(),
        id: Uuid::now_v7(),
        name: "clip.mp4".into(),
        kind: LayerKind::Footage { item },
        in_point: t(0, 1),
        out_point: t(10, 1),
        start_offset: t(0, 1),
        transform: TransformGroup::default(),
        matte: None,
        parent: None,
        label: 0,
        volume_db: crate::anim::Property::zero(),
        pan: crate::anim::Property::zero(),
        audio_only: false,
        audio_streams: Default::default(),
        adjustment: false,
        pitch_follows_speed: false,
        audio_routes: Default::default(),
        audio_gain_db: 0.0,
        automation: Default::default(),
        duck: None,
        retime: None,
        interpolation: Default::default(),
        parked_flow: None,
        grade_versions: None,
        graph_inputs: None,
        blend: Default::default(),
        masks: Vec::new(),
        paint: Vec::new(),
        puppet: None,
        effects: Vec::new(),
        styles: Vec::new(),
        switches: Switches::default(),
        extra: serde_json::Map::new(),
    }
}

fn json(doc: &Document) -> String {
    serde_json::to_string(doc).unwrap()
}

fn scripted_ops(doc: &Document) -> (Vec<Op>, Uuid) {
    let comp = test_comp();
    let comp_id = comp.id;
    let footage = FootageItem {
        sequence: None,
        id: Uuid::now_v7(),
        name: "capture.mp4".into(),
        extra: serde_json::Map::new(),
        media: MediaRef {
            relative_path: "footage/capture.mp4".into(),
            absolute_path: "/tmp/capture.mp4".into(),
            fingerprint: None,
            extra: serde_json::Map::new(),
        },
        colour_space: None,
        source_layer: None,
        interpretation: Default::default(),
    };
    let layer = test_layer(footage.id);
    let layer_id = layer.id;
    let _ = doc;
    (
        vec![
            Op::AddItem {
                index: 0,
                item: Box::new(ProjectItem::Footage(footage)),
            },
            Op::AddItem {
                index: 1,
                item: Box::new(ProjectItem::Composition(comp.into())),
            },
            Op::AddLayer {
                comp: comp_id,
                index: 0,
                layer: Box::new(layer),
            },
            Op::SetLayerSpan {
                comp: comp_id,
                layer: layer_id,
                in_point: t(1, 2),
                out_point: t(19, 2),
                start_offset: t(1, 2),
            },
            Op::RenameLayer {
                comp: comp_id,
                layer: layer_id,
                name: "hero shot".into(),
            },
            Op::RenameItem {
                id: comp_id,
                name: "Main edit".into(),
            },
        ],
        comp_id,
    )
}

fn doc_with_layer() -> (DocumentStore, Uuid, Uuid) {
    let comp = test_comp();
    let comp_id = comp.id;
    let layer = test_layer(Uuid::now_v7());
    let layer_id = layer.id;
    let store = DocumentStore::new(Document::new());
    store
        .commit(Op::AddItem {
            index: 0,
            item: Box::new(ProjectItem::Composition(comp.into())),
        })
        .expect("the comp goes in");
    store
        .commit(Op::AddLayer {
            comp: comp_id,
            index: 0,
            layer: Box::new(layer),
        })
        .expect("the layer goes in");
    (store, comp_id, layer_id)
}

fn lock(store: &DocumentStore, comp: Uuid, layer: Uuid, locked: bool) {
    store
        .commit(Op::SetLayerLocked {
            comp,
            layer,
            locked,
        })
        .expect("the lock switch is never itself refused");
}

mod retime_property;
