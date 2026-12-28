use super::*;

#[test]
fn camera_zoom_and_three_d_ops_round_trip_through_undo() {
    use crate::anim::Animation;
    use crate::model::{Layer, LayerKind, Switches, TransformGroup};
    use crate::time::CompTime;
    let store = DocumentStore::new(Document::new());
    let (ops, comp_id) = scripted_ops(&store.snapshot());
    let mut layer_id = None;
    for op in &ops {
        if let Op::AddLayer { layer, .. } = op {
            layer_id = Some(layer.id);
        }
    }
    for op in ops {
        store.commit(op).unwrap();
    }
    let layer_id = layer_id.unwrap();
    let cam_id = uuid::Uuid::now_v7();
    let duration = store.snapshot().comp(comp_id).unwrap().duration.0;
    store
        .commit(Op::AddLayer {
            comp: comp_id,
            index: 0,
            layer: Box::new(Layer {
                graph: Default::default(),
                markers: Vec::new(),
                id: cam_id,
                name: "Camera".into(),
                kind: LayerKind::Camera {
                    zoom: crate::anim::Property::fixed(1000.0),
                    solve_link: None,
                    correction_base: None,
                    options: Default::default(),
                },
                in_point: CompTime(Rational::ZERO),
                out_point: CompTime(duration),
                start_offset: CompTime(Rational::ZERO),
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
            }),
        })
        .unwrap();

    store
        .commit(Op::SetCameraZoom {
            comp: comp_id,
            layer: cam_id,
            animation: Animation::Static(2500.0),
        })
        .unwrap();
    store
        .commit(Op::SetLayerThreeD {
            comp: comp_id,
            layer: layer_id,
            three_d: true,
        })
        .unwrap();

    let doc = store.snapshot();
    let comp = doc.comp(comp_id).unwrap();
    assert_eq!(comp.camera_pose(1.0).unwrap().zoom, 2500.0);
    let layer = comp.layers.iter().find(|l| l.id == layer_id).unwrap();
    assert!(layer.switches.three_d);

    store
        .commit(Op::SetLayerAudible {
            comp: comp_id,
            layer: layer_id,
            audible: false,
        })
        .unwrap();
    assert!(
        !store
            .snapshot()
            .comp(comp_id)
            .unwrap()
            .layers
            .iter()
            .find(|l| l.id == layer_id)
            .unwrap()
            .switches
            .audible
    );
    store.undo().unwrap();
    assert!(
        store
            .snapshot()
            .comp(comp_id)
            .unwrap()
            .layers
            .iter()
            .find(|l| l.id == layer_id)
            .unwrap()
            .switches
            .audible
    );

    let clp = |s: &DocumentStore| {
        s.snapshot()
            .comp(comp_id)
            .unwrap()
            .layers
            .iter()
            .find(|l| l.id == layer_id)
            .unwrap()
            .switches
            .collapse
    };
    store
        .commit(Op::SetLayerCollapse {
            comp: comp_id,
            layer: layer_id,
            collapse: true,
        })
        .unwrap();
    assert!(clp(&store));
    store.undo().unwrap();
    assert!(!clp(&store));

    let stack = vec![crate::model::EffectInstance {
        id: Uuid::now_v7(),
        effect: crate::model::EffectKey {
            namespace: crate::model::EffectNamespace::Builtin,
            match_name: "glow".into(),
            version: 1,
            extra: serde_json::Map::new(),
        },
        enabled: true,
        params: Vec::new(),
        sample_temporally: true,
        custom_name: None,
        linked_pairs: Vec::new(),
        plugin_state: None,
        roto: None,
        extra: serde_json::Map::new(),
    }];
    store
        .commit(Op::SetLayerEffects {
            comp: comp_id,
            layer: layer_id,
            effects: stack.clone(),
        })
        .unwrap();
    let has_fx = |s: &DocumentStore| {
        !s.snapshot()
            .comp(comp_id)
            .unwrap()
            .layers
            .iter()
            .find(|l| l.id == layer_id)
            .unwrap()
            .effects
            .is_empty()
    };
    assert!(has_fx(&store));
    store.undo().unwrap();
    assert!(!has_fx(&store));
    store
        .commit(Op::SetLayerFx {
            comp: comp_id,
            layer: layer_id,
            fx: false,
        })
        .unwrap();
    store.undo().unwrap();
    assert!(
        store
            .snapshot()
            .comp(comp_id)
            .unwrap()
            .layers
            .iter()
            .find(|l| l.id == layer_id)
            .unwrap()
            .switches
            .fx
    );

    let vis = |s: &DocumentStore| {
        s.snapshot()
            .comp(comp_id)
            .unwrap()
            .layers
            .iter()
            .find(|l| l.id == layer_id)
            .unwrap()
            .switches
            .visible
    };
    store
        .commit(Op::SetLayerVisible {
            comp: comp_id,
            layer: layer_id,
            visible: false,
        })
        .unwrap();
    assert!(!vis(&store));
    store.undo().unwrap();
    assert!(vis(&store));

    let lock_label = |s: &DocumentStore| {
        let doc = s.snapshot();
        let l = doc
            .comp(comp_id)
            .unwrap()
            .layers
            .iter()
            .find(|l| l.id == layer_id)
            .unwrap()
            .clone();
        (l.switches.locked, l.label)
    };
    store
        .commit(Op::SetLayerLocked {
            comp: comp_id,
            layer: layer_id,
            locked: true,
        })
        .unwrap();
    store
        .commit(Op::SetLayerLabel {
            comp: comp_id,
            layer: layer_id,
            label: 3,
        })
        .unwrap();
    assert_eq!(lock_label(&store), (true, 3));
    store.undo().unwrap();
    assert_eq!(lock_label(&store), (true, 0));
    store.undo().unwrap();
    assert_eq!(lock_label(&store), (false, 0));

    let media_of = |s: &DocumentStore, id: Uuid| {
        s.snapshot().items.iter().find_map(|i| match i {
            ProjectItem::Footage(f) if f.id == id => Some(f.media.clone()),
            _ => None,
        })
    };
    let footage_id = store.snapshot().items.iter().find_map(|i| match i {
        ProjectItem::Footage(f) => Some(f.id),
        _ => None,
    });
    if let Some(fid) = footage_id {
        let before = media_of(&store, fid).unwrap();
        let mut relinked = before.clone();
        relinked.relative_path = "media/moved.mp4".into();
        relinked.absolute_path = "/new/place/moved.mp4".into();
        store
            .commit(Op::SetMediaRef {
                id: fid,
                media: Box::new(relinked.clone()),
            })
            .unwrap();
        assert_eq!(media_of(&store, fid).unwrap(), relinked);
        store.undo().unwrap();
        assert_eq!(
            media_of(&store, fid).unwrap(),
            before,
            "relink undoes whole"
        );
    }

    let vol = |s: &DocumentStore| {
        s.snapshot()
            .comp(comp_id)
            .unwrap()
            .layers
            .iter()
            .find(|l| l.id == layer_id)
            .unwrap()
            .volume_db
            .value_at(0.0)
    };
    store
        .commit(Op::SetLayerVolume {
            comp: comp_id,
            layer: layer_id,
            animation: Animation::Static(-12.0),
            slot: None,
        })
        .unwrap();
    assert_eq!(vol(&store), -12.0);
    store.undo().unwrap();
    assert_eq!(vol(&store), 0.0, "default volume is unity (0 dB)");

    let routes = |s: &DocumentStore| {
        s.snapshot()
            .comp(comp_id)
            .unwrap()
            .layers
            .iter()
            .find(|l| l.id == layer_id)
            .unwrap()
            .audio_routes
            .clone()
    };
    let mut bus = test_layer(Uuid::now_v7());
    bus.kind = LayerKind::Null;
    bus.audio_only = true;
    let bus_id = bus.id;
    store
        .commit(Op::AddLayer {
            comp: comp_id,
            index: 0,
            layer: Box::new(bus),
        })
        .unwrap();
    let routed = crate::routes::AudioRoutes {
        output: Some(bus_id),
        sends: Vec::new(),
        ..Default::default()
    };
    store
        .commit(Op::SetLayerRoutes {
            comp: comp_id,
            layer: layer_id,
            routes: routed.clone(),
        })
        .unwrap();
    assert_eq!(routes(&store), routed);
    store.undo().unwrap();
    assert!(routes(&store).is_master());
    assert!(
        store
            .commit(Op::SetLayerRoutes {
                comp: comp_id,
                layer: bus_id,
                routes: crate::routes::AudioRoutes {
                    output: Some(layer_id),
                    sends: Vec::new(),
                    ..Default::default()
                },
            })
            .is_err(),
        "a route to something that is not a bus is refused"
    );

    let layer_of = |s: &DocumentStore| {
        s.snapshot()
            .comp(comp_id)
            .unwrap()
            .layers
            .iter()
            .find(|l| l.id == layer_id)
            .unwrap()
            .clone()
    };
    let before = layer_of(&store);
    let duck = crate::mixer::Duck::behind(bus_id);
    for op in [
        Op::SetLayerAudioGain {
            comp: comp_id,
            layer: layer_id,
            db: -3.0,
        },
        Op::SetLayerAutomation {
            comp: comp_id,
            layer: layer_id,
            mode: crate::mixer::AutomationMode::Trim,
        },
        Op::SetLayerSoloSafe {
            comp: comp_id,
            layer: layer_id,
            solo_safe: true,
        },
        Op::SetLayerDuck {
            comp: comp_id,
            layer: layer_id,
            duck: Some(duck),
        },
    ] {
        store.commit(op).unwrap();
    }
    let set = layer_of(&store);
    assert_eq!(set.audio_gain_db, -3.0);
    assert_eq!(set.automation, crate::mixer::AutomationMode::Trim);
    assert!(set.switches.solo_safe);
    assert_eq!(set.duck, Some(duck));
    for _ in 0..4 {
        store.undo().unwrap();
    }
    assert_eq!(layer_of(&store), before);
    store.undo().unwrap();

    let master = |s: &DocumentStore| s.snapshot().comp(comp_id).unwrap().master_volume_db;
    assert_eq!(master(&store), 0.0, "a comp opens at unity master");
    store
        .commit(Op::SetMasterVolume {
            comp: comp_id,
            db: -4.5,
        })
        .unwrap();
    assert_eq!(master(&store), -4.5);
    store.undo().unwrap();
    assert_eq!(master(&store), 0.0);
    let comp_of = |s: &DocumentStore| s.snapshot().comp(comp_id).unwrap().clone();
    let before = comp_of(&store);
    let keys = Animation::Keyframed(vec![crate::anim::Keyframe {
        time: crate::time::Rational::ZERO,
        value: -6.0,
        interp_in: crate::anim::SideInterp::Linear,
        interp_out: crate::anim::SideInterp::Linear,
    }]);
    let target = crate::mixer::LoudnessTarget {
        lufs: -14.0,
        true_peak_db: -1.0,
    };
    for op in [
        Op::SetMasterAutomation {
            comp: comp_id,
            keys: Some(keys.clone()),
        },
        Op::SetMasterAutomationMode {
            comp: comp_id,
            mode: crate::mixer::AutomationMode::Latch,
        },
        Op::SetLoudnessTarget {
            comp: comp_id,
            target: Some(target),
        },
    ] {
        store.commit(op).unwrap();
    }
    let set = comp_of(&store);
    assert_eq!(set.master_keys, Some(keys));
    assert_eq!(set.master_automation, crate::mixer::AutomationMode::Latch);
    assert_eq!(set.loudness_target, Some(target));
    for _ in 0..3 {
        store.undo().unwrap();
    }
    assert_eq!(comp_of(&store), before);

    let grid = |s: &DocumentStore| s.snapshot().comp(comp_id).unwrap().beat_grid;
    assert_eq!(grid(&store), None, "a comp opens with no beat grid");
    let confirmed =
        crate::markers::BeatGrid::new(128.0, crate::time::Rational::new(1, 100).unwrap());
    store
        .commit(Op::SetBeatGrid {
            comp: comp_id,
            grid: Some(confirmed),
        })
        .unwrap();
    assert_eq!(grid(&store), Some(confirmed));
    store.undo().unwrap();
    assert_eq!(grid(&store), None);
    assert!(
        store
            .commit(Op::SetBeatGrid {
                comp: comp_id,
                grid: Some(crate::markers::BeatGrid::new(
                    0.0,
                    crate::time::Rational::ZERO
                )),
            })
            .is_err(),
        "a grid with no tempo is no grid"
    );

    store.undo().unwrap();
    store.undo().unwrap();
    let doc = store.snapshot();
    let comp = doc.comp(comp_id).unwrap();
    assert_eq!(comp.camera_pose(1.0).unwrap().zoom, 1000.0);
    let layer = comp.layers.iter().find(|l| l.id == layer_id).unwrap();
    assert!(!layer.switches.three_d);

    assert!(store
        .commit(Op::SetCameraZoom {
            comp: comp_id,
            layer: layer_id,
            animation: Animation::Static(1.0),
        })
        .is_err());
}

#[test]
fn batch_folder_and_settings_ops_round_trip() {
    use crate::model::{Folder, LinearColour, SolidDef};
    use crate::ops::AutoFolderKind;
    use crate::time::{Duration, FrameRate};
    let store = DocumentStore::new(Document::new());
    let (ops, comp_id) = scripted_ops(&store.snapshot());
    for op in ops {
        store.commit(op).unwrap();
    }

    let folder_id = uuid::Uuid::now_v7();
    let solid_id = uuid::Uuid::now_v7();
    let n_items = store.snapshot().items.len();
    store
        .commit(Op::Batch {
            ops: vec![
                Op::AddItem {
                    index: n_items,
                    item: Box::new(ProjectItem::Folder(Folder {
                        id: folder_id,
                        name: "Solids".into(),
                        children: Vec::new(),
                        extra: serde_json::Map::new(),
                    })),
                },
                Op::SetAutoFolder {
                    kind: AutoFolderKind::Solids,
                    folder: Some(folder_id),
                },
                Op::AddItem {
                    index: n_items + 1,
                    item: Box::new(ProjectItem::Solid(SolidDef {
                        id: solid_id,
                        name: "White solid".into(),
                        colour: LinearColour([1.0, 1.0, 1.0, 1.0]),
                        width: 1920,
                        height: 1080,
                        extra: serde_json::Map::new(),
                    })),
                },
                Op::SetFolderChildren {
                    folder: folder_id,
                    children: vec![solid_id],
                },
            ],
        })
        .unwrap();
    let doc = store.snapshot();
    assert_eq!(doc.auto_folders.solids, Some(folder_id));
    assert_eq!(doc.folder(folder_id).unwrap().children, vec![solid_id]);
    assert!(doc.solid(solid_id).is_some());
    assert!(!doc.root_items().contains(&solid_id), "filed, not root");

    store.undo().unwrap();
    let doc = store.snapshot();
    assert_eq!(doc.auto_folders.solids, None);
    assert!(doc.solid(solid_id).is_none());
    assert!(doc.folder(folder_id).is_none());
    store.redo().unwrap();

    let before = store.snapshot();
    assert!(store
        .commit(Op::Batch {
            ops: vec![
                Op::RenameItem {
                    id: folder_id,
                    name: "Renamed".into(),
                },
                Op::RemoveItem {
                    id: uuid::Uuid::now_v7(),
                },
            ],
        })
        .is_err());
    assert_eq!(*store.snapshot(), *before, "all-or-nothing");

    store
        .commit(Op::SetCompSettings {
            comp: comp_id,
            name: "Retitled".into(),
            width: 1280,
            height: 720,
            frame_rate: FrameRate::new(24, 1).unwrap(),
            duration: Duration(Rational::new(5, 1).unwrap()),
            background: LinearColour([0.1, 0.1, 0.1, 1.0]),
        })
        .unwrap();
    let doc = store.snapshot();
    let comp = doc.comp(comp_id).unwrap();
    assert_eq!((comp.width, comp.height), (1280, 720));
    assert_eq!(comp.name, "Retitled");
    store.undo().unwrap();
    let comp2 = store.snapshot();
    let comp2 = comp2.comp(comp_id).unwrap();
    assert_eq!((comp2.width, comp2.height), (1920, 1080));

    store
        .commit(Op::SetSolidDef {
            def: solid_id,
            name: "Grey solid".into(),
            colour: LinearColour([0.5, 0.5, 0.5, 1.0]),
            width: 640,
            height: 480,
        })
        .unwrap();
    assert_eq!(store.snapshot().solid(solid_id).unwrap().width, 640);
    store.undo().unwrap();
    assert_eq!(store.snapshot().solid(solid_id).unwrap().width, 1920);
    assert!(store
        .commit(Op::SetSolidDef {
            def: comp_id,
            name: "x".into(),
            colour: LinearColour([0.0, 0.0, 0.0, 1.0]),
            width: 1,
            height: 1,
        })
        .is_err());
}

#[test]
fn layers_saved_before_transforms_existed_still_load() {
    let old = r#"{
        "id": "018f0e9a-0000-7000-8000-000000000001",
        "name": "clip.mp4",
        "kind": { "Footage": { "item": "018f0e9a-0000-7000-8000-000000000002" } },
        "in_point": [0, 1],
        "out_point": [10, 1],
        "start_offset": [0, 1],
        "switches": { "visible": true, "audible": true, "locked": false }
    }"#;
    let layer: crate::model::Layer = serde_json::from_str(old).unwrap();
    assert_eq!(layer.transform.opacity.value_at(0.0), 100.0);
    assert_eq!(layer.transform.scale_x.value_at(0.0), 100.0);
}

#[test]
fn invalid_ops_leave_document_untouched() {
    let store = DocumentStore::new(Document::new());
    let before = json(&store.snapshot());
    let bogus = Op::RemoveItem { id: Uuid::now_v7() };
    assert!(store.commit(bogus).is_err());
    assert_eq!(json(&store.snapshot()), before);
    assert!(!store.can_undo());
}

/// The read model's freshness check: every published snapshot has
/// a new revision number, and a refused op leaves it alone. Fails without
/// the bump on any one of commit, undo or redo — the frontend would then
/// keep drawing a stale copy after exactly that kind of edit.
#[test]
fn every_published_snapshot_has_a_new_revision() {
    let store = DocumentStore::new(Document::new());
    let r0 = store.revision();
    let other = DocumentStore::new(Document::new());
    assert_ne!(r0, other.revision(), "another project has its own");

    let comp = test_comp();
    let id = comp.id;
    store
        .commit(Op::AddItem {
            index: 0,
            item: Box::new(ProjectItem::Composition(comp.into())),
        })
        .unwrap();
    let r1 = store.revision();
    assert_ne!(r0, r1, "a commit publishes a new revision");

    store.undo().unwrap();
    let r2 = store.revision();
    assert_ne!(r1, r2, "an undo publishes a new revision");

    store.redo().unwrap();
    let r3 = store.revision();
    assert_ne!(r2, r3, "a redo publishes a new revision");
    assert!(store.snapshot().comp(id).is_some());

    assert!(store.commit(Op::RemoveItem { id: Uuid::now_v7() }).is_err());
    assert_eq!(store.revision(), r3, "a refused op moves nothing");
}

/// Taking a **wired** effect out of the stack takes its wires with it, in
/// the same undo step — and one undo puts both back.
///
/// Without the prune the graph kept an edge naming a box that was gone, and
/// the next graph write of any kind was refused for it.
#[test]
fn removing_a_wired_effect_takes_its_wires_with_it() {
    use crate::graph::{Edge, InputRef, LayerGraph, NodeRef, OutputRef};
    let (store, comp, layer) = doc_with_layer();

    let blur = crate::fx::builtins::instantiate("blur").expect("the catalogue knows it");
    let blur_id = blur.id;
    store
        .commit(Op::SetLayerEffects {
            comp,
            layer,
            effects: vec![blur],
        })
        .expect("the stack goes in");

    let wiggle = crate::fx::builtins::instantiate("wiggle").expect("the catalogue knows it");
    let wiggle_id = wiggle.id;
    let wired = LayerGraph {
        widths: Vec::new(),
        notes: Vec::new(),
        ties: Vec::new(),
        looks: Default::default(),
        out_unwired: false,
        nodes: vec![wiggle],
        edges: vec![Edge {
            from: OutputRef::Driver {
                node: wiggle_id,
                port: "value".into(),
            },
            to: InputRef::Param {
                node: NodeRef::Effect(blur_id),
                port: "radius".into(),
            },
        }],
        layout: vec![
            (NodeRef::Driver(wiggle_id), [40.0, 12.0]),
            (NodeRef::Effect(blur_id), [80.0, 12.0]),
        ],
        exposed: vec![NodeRef::Effect(blur_id)],
        groups: Vec::new(),
    };
    store
        .commit(Op::SetLayerGraph {
            comp,
            layer,
            graph: Box::new(wired.clone()),
        })
        .expect("a well-formed graph is accepted");

    let read = |store: &DocumentStore| -> LayerGraph {
        store
            .snapshot()
            .comp(comp)
            .and_then(|c| c.layers.iter().find(|l| l.id == layer))
            .expect("the layer")
            .graph
            .clone()
    };

    store
        .commit(Op::SetLayerEffects {
            comp,
            layer,
            effects: Vec::new(),
        })
        .expect("the removal applies");

    let pruned = read(&store);
    assert!(pruned.edges.is_empty(), "the wire goes with the box");
    assert_eq!(
        pruned.layout,
        vec![(NodeRef::Driver(wiggle_id), [40.0, 12.0])],
        "so does its place on the canvas"
    );
    assert!(pruned.exposed.is_empty(), "and its E badge");
    assert_eq!(pruned.nodes.len(), 1, "the driver itself stays");
    pruned
        .validate(&[])
        .expect("what is left must be a graph the engine accepts");

    store
        .commit(Op::SetLayerGraph {
            comp,
            layer,
            graph: Box::new(LayerGraph {
                layout: vec![(NodeRef::Driver(wiggle_id), [4.0, 4.0])],
                ..pruned
            }),
        })
        .expect("a box may still be dragged after the removal");

    store.undo().expect("undo applies");
    assert!(
        store.undo().expect("undo applies").is_some(),
        "one gesture, one undo step"
    );
    assert_eq!(read(&store), wired, "the undo brings the wires back");
}
