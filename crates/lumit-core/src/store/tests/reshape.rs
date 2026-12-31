use super::*;
use crate::anim::Property;

#[test]
fn cropping_a_comp_to_a_region_round_trips() {
    let store = DocumentStore::new(Document::new());
    let mut comp = test_comp();
    let comp_id = comp.id;
    let mut free = test_layer(Uuid::now_v7());
    free.transform.position_x = Property::fixed(960.0);
    free.transform.position_y = Property::fixed(540.0);
    let free_id = free.id;
    let mut child = test_layer(Uuid::now_v7());
    child.parent = Some(free_id);
    child.transform.position_x = Property::fixed(100.0);
    let child_id = child.id;
    let mut camera = test_layer(Uuid::now_v7());
    let options = crate::camera_options::CameraOptions {
        point_of_interest: [960.0, 540.0, 0.0].map(Property::fixed),
        ..Default::default()
    };
    camera.kind = LayerKind::Camera {
        zoom: Property::fixed(1000.0),
        options: Box::new(options),
        solve_link: None,
        correction_base: None,
    };
    let camera_id = camera.id;
    let mut orphan = test_layer(Uuid::now_v7());
    orphan.parent = Some(Uuid::now_v7());
    let orphan_id = orphan.id;
    let was_at = orphan.transform.position_x.value_at(0.0);
    let mut grade = test_layer(Uuid::now_v7());
    grade.kind = LayerKind::Adjustment;
    for (prop, at) in [
        (TransformProp::PositionX, 960.0),
        (TransformProp::PositionY, 540.0),
        (TransformProp::AnchorX, 960.0),
        (TransformProp::AnchorY, 540.0),
    ] {
        *grade.prop_mut(prop).unwrap() = Property::fixed(at);
    }
    grade.effects = vec![crate::fx::builtins::instantiate("twirl").unwrap()];
    let grade_id = grade.id;
    comp.layers = vec![free, child, camera, orphan, grade];
    comp.groups = vec![crate::group::LayerGroup {
        id: Uuid::now_v7(),
        name: "G".into(),
        label: 0,
        position: None,
        pass_through: false,
        retime: None,
        members: vec![free_id],
        effects: vec![crate::fx::builtins::instantiate("twirl").unwrap()],
    }];
    let mut outer = test_comp();
    outer.id = Uuid::now_v7();
    let outer_id = outer.id;
    let mut placed = test_layer(Uuid::now_v7());
    placed.kind = LayerKind::Precomp { comp: comp_id };
    placed.transform.anchor_x = Property::fixed(960.0);
    placed.transform.anchor_y = Property::fixed(540.0);
    placed.masks = vec![crate::mask::Mask::rectangle(300.0, 200.0, 100.0, 100.0)];
    placed.paint = vec![crate::paint::PaintStroke::new("Dab", vec![(300.0, 200.0)])];
    placed.effects = vec![crate::fx::builtins::instantiate("twirl").unwrap()];
    placed.switches.locked = true;
    let placed_id = placed.id;
    let mut hung = test_layer(Uuid::now_v7());
    hung.parent = Some(placed_id);
    hung.transform.position_x = Property::fixed(100.0);
    hung.transform.position_y = Property::fixed(50.0);
    let hung_id = hung.id;
    outer.layers = vec![placed, hung];
    for (index, comp) in [comp, outer].into_iter().enumerate() {
        store
            .commit(Op::AddItem {
                index,
                item: Box::new(ProjectItem::Composition(comp.into())),
            })
            .unwrap();
    }
    let before = json(&store.snapshot());

    store
        .commit(Op::CropCompToRegion {
            comp: comp_id,
            x: 200.0,
            y: 100.0,
            width: 640,
            height: 480,
        })
        .unwrap();

    let doc = store.snapshot();
    let c = doc.comp(comp_id).unwrap();
    assert_eq!((c.width, c.height), (640, 480));
    assert_eq!(c.duration, test_comp().duration, "cropping is not a trim");
    let layer = |c: &Composition, id: Uuid| c.layers.iter().find(|l| l.id == id).cloned().unwrap();
    let free = layer(c, free_id);
    assert_eq!(free.transform.position_x.value_at(0.0), 760.0);
    assert_eq!(free.transform.position_y.value_at(0.0), 440.0);
    assert_eq!(
        layer(c, child_id).transform.position_x.value_at(0.0),
        100.0,
        "a parented layer moves with its parent, not on its own"
    );
    let grade = layer(c, grade_id);
    let at = |p| grade.prop(p).unwrap().value_at(0.0);
    assert_eq!(at(TransformProp::PositionX), at(TransformProp::AnchorX));
    assert_eq!(at(TransformProp::PositionY), at(TransformProp::AnchorY));
    for twirl in [&grade.effects[0], &c.groups[0].effects[0]] {
        assert_eq!(twirl.float_at("centre_x", 0.0), Some(760.0));
        assert_eq!(twirl.float_at("centre_y", 0.0), Some(440.0));
    }
    let orphan = layer(c, orphan_id).transform.position_x.value_at(0.0);
    assert_eq!(orphan, was_at - 200.0);
    let aim = layer(c, camera_id);
    let aim = [TransformProp::PoiX, TransformProp::PoiY].map(|p| aim.prop(p).unwrap());
    assert_eq!(aim.map(|p| p.value_at(0.0)), [760.0, 440.0]);
    let outer = doc.comp(outer_id).unwrap();
    let placed = layer(outer, placed_id);
    assert_eq!(
        (
            placed.transform.anchor_x.value_at(0.0),
            placed.transform.anchor_y.value_at(0.0)
        ),
        (760.0, 440.0),
        "the picture stays where the comp is nested"
    );
    assert!(placed.switches.locked, "the lock goes back on");
    assert_eq!(placed.masks[0].path.vertices[0].pos, (100.0, 100.0));
    assert_eq!(placed.paint[0].points, vec![(100.0, 100.0)]);
    assert_eq!(placed.effects[0].float_at("centre_x", 0.0), Some(760.0));
    assert_eq!(placed.effects[0].float_at("centre_y", 0.0), Some(440.0));
    let hung = layer(outer, hung_id);
    assert_eq!(
        (
            hung.transform.position_x.value_at(0.0),
            hung.transform.position_y.value_at(0.0)
        ),
        (-100.0, -50.0),
        "a layer parented to the nesting layer stays where it was"
    );

    store.undo().unwrap();
    assert_eq!(json(&store.snapshot()), before, "one undo puts it all back");
}

#[test]
fn undo_works_once_a_bus_is_gone_and_the_comp_is_shorter() {
    let secs = |s| CompTime(Rational::new(s, 1).unwrap());
    let mut comp = test_comp();
    let comp_id = comp.id;
    comp.duration = Duration(Rational::new(10, 1).unwrap());
    comp.work_area = Some((secs(6), secs(8)));
    let mut bus = test_layer(Uuid::now_v7());
    bus.kind = LayerKind::Null;
    bus.audio_only = true;
    let mut voice = test_layer(Uuid::now_v7());
    voice.audio_routes.output = Some(bus.id);
    let effect = crate::fx::builtins::instantiate("audio_compressor").unwrap();
    let key = test_layer(Uuid::now_v7());
    voice.audio_routes.set_sidechain(effect.id, Some(key.id));
    voice.effects.push(effect);
    let (bus_id, key_id, voice_id) = (bus.id, key.id, voice.id);
    comp.layers = vec![bus, key, voice];
    let mut doc = Document::new();
    doc.items
        .push(ProjectItem::Composition(comp.clone().into()));
    let store = DocumentStore::new(doc);
    let before = json(&store.snapshot());
    let edits = [
        Op::RemoveLayer {
            comp: comp_id,
            layer: bus_id,
        },
        Op::RemoveLayer {
            comp: comp_id,
            layer: key_id,
        },
        Op::SetLayerRoutes {
            comp: comp_id,
            layer: voice_id,
            routes: Default::default(),
        },
        Op::SetCompSettings {
            comp: comp_id,
            name: comp.name,
            width: comp.width,
            height: comp.height,
            frame_rate: comp.frame_rate,
            duration: Duration(Rational::new(5, 1).unwrap()),
            background: comp.background,
        },
        Op::SetWorkArea {
            comp: comp_id,
            work_area: Some((secs(1), secs(3))),
        },
    ];
    let count = edits.len();
    for edit in edits {
        store.commit(edit).unwrap();
    }
    for _ in 0..count {
        store.undo().unwrap();
    }
    assert_eq!(json(&store.snapshot()), before);
}

#[test]
fn undo_takes_back_a_layer_added_locked() {
    let comp = test_comp();
    let comp_id = comp.id;
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Composition(comp.into()));
    let store = DocumentStore::new(doc);
    let before = json(&store.snapshot());
    let mut layer = test_layer(Uuid::now_v7());
    layer.switches.locked = true;
    store
        .commit(Op::AddLayer {
            comp: comp_id,
            index: 0,
            layer: Box::new(layer),
        })
        .unwrap();
    let after = json(&store.snapshot());
    store.undo().unwrap();
    assert_eq!(json(&store.snapshot()), before);
    store.redo().unwrap();
    assert_eq!(json(&store.snapshot()), after);
}

#[test]
fn a_mark_joins_a_step_made_of_several_edits() {
    let comp = test_comp();
    let on = comp.id;
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Composition(comp.into()));
    let store = DocumentStore::new(doc);
    let before = json(&store.snapshot());
    store.begin_undo_group();
    for _ in 0..2 {
        store
            .commit(Op::AddLayer {
                comp: on,
                index: 0,
                layer: Box::new(test_layer(Uuid::now_v7())),
            })
            .unwrap();
    }
    store.end_undo_group();
    store
        .commit_into_last(Op::SetSoundMix { comp: on, on: true })
        .unwrap();
    store.undo().unwrap();
    assert_eq!(json(&store.snapshot()), before);
}

#[test]
fn cropping_a_node_graph_moves_its_effect_points() {
    use crate::comp_graph::{CompGraph, GraphNode};
    let store = DocumentStore::new(Document::default());
    let mut comp = test_comp();
    comp.layers.clear();
    let mut graph = CompGraph::new_with_output();
    let twirl = crate::fx::builtins::instantiate("twirl").unwrap();
    graph.nodes.push(GraphNode::Fx(twirl));
    for name in ["grid", "vary_points", "transform_points", "particulate"] {
        let effect = crate::fx::builtins::instantiate(name).unwrap();
        graph.nodes.push(GraphNode::Fx(effect));
    }
    comp.graph = Some(graph);
    let id = comp.id;
    let item = Box::new(ProjectItem::Composition(comp.into()));
    store.commit(Op::AddItem { index: 0, item }).unwrap();
    store
        .commit(Op::CropCompToRegion {
            comp: id,
            x: 200.0,
            y: 100.0,
            width: 640,
            height: 480,
        })
        .unwrap();
    let doc = store.snapshot();
    let graph = doc.comp(id).unwrap().graph.as_ref().unwrap();
    let GraphNode::Fx(twirl) = &graph.nodes[1] else {
        panic!("the Twirl")
    };
    assert_eq!(twirl.float_at("centre_x", 0.0), Some(760.0));
    assert_eq!(twirl.float_at("centre_y", 0.0), Some(440.0));
    let mut moved = Vec::new();
    for node in &graph.nodes[2..] {
        let GraphNode::Fx(effect) = node else {
            continue;
        };
        let name = &effect.effect.match_name;
        let before = crate::fx::builtins::instantiate(name).unwrap();
        for row in &effect.params {
            let id = row.id.as_str();
            if effect.float_at(id, 0.0) != before.float_at(id, 0.0) && id != "seed" {
                moved.push(format!("{name} {id}"));
            }
        }
    }
    assert_eq!(
        moved,
        [
            "grid position_x",
            "grid position_y",
            "grid corner_x",
            "grid corner_y",
            "vary_points centre_x",
            "vary_points centre_y",
            "transform_points anchor_x",
            "transform_points anchor_y",
            "particulate position_x",
            "particulate position_y",
            "particulate field_x",
            "particulate field_y",
            "particulate emitter_position_x",
            "particulate emitter_position_y",
            "particulate target_x",
            "particulate target_y",
        ]
    );
}

#[test]
fn undoing_a_new_size_puts_the_clips_showing_it_back_as_they_were() {
    use crate::sequence::geometry::{PicturePlacement, Sizing};
    use crate::sequence::{Clip, ClipSource};
    let shown = test_comp();
    let shown_size = (f64::from(shown.width), f64::from(shown.height));
    let solid = SolidDef {
        id: Uuid::now_v7(),
        name: "Solid".into(),
        colour: LinearColour([1.0; 4]),
        width: 1920,
        height: 1080,
        extra: serde_json::Map::new(),
    };
    let mut row = test_layer(Uuid::now_v7());
    let one = crate::time::Rational::ONE;
    let clip = |source, start: i64, canvas: Option<(f64, f64)>| {
        let start = crate::time::Rational::new(start, 1).unwrap();
        let mut clip = Clip::new(source, crate::time::Rational::ZERO, one, start, one);
        clip.placement =
            canvas.map(|canvas| Box::new(PicturePlacement::new(shown_size, canvas, Sizing::Fit)));
        clip
    };
    let (comp_id, solid_id) = (shown.id, solid.id);
    let sources = [ClipSource::Comp(comp_id), ClipSource::Solid(solid_id)];
    let clips = sources.into_iter().zip([0, 3]).flat_map(|(source, at)| {
        [
            clip(source, at, None),
            clip(source, at + 1, Some(shown_size)),
            clip(source, at + 2, Some((640.0, 248.0))),
        ]
    });
    row.kind = LayerKind::Sequence {
        clips: clips.collect::<Vec<_>>().into(),
    };
    row.switches.locked = true;
    let mut outer = test_comp();
    outer.id = Uuid::now_v7();
    outer.layers = vec![row];
    let mut doc = Document::new();
    doc.items = vec![
        ProjectItem::Composition(shown.into()),
        ProjectItem::Composition(outer.into()),
        ProjectItem::Solid(solid),
    ];
    let store = DocumentStore::new(doc);
    let resizes = [
        Op::CropCompToRegion {
            comp: comp_id,
            x: 0.0,
            y: 471.0,
            width: 1920,
            height: 138,
        },
        Op::SetSolidDef {
            def: solid_id,
            name: "Solid".into(),
            colour: LinearColour([1.0; 4]),
            width: 700,
            height: 138,
        },
    ];
    for resize in resizes {
        let before = json(&store.snapshot());
        store.commit(resize).unwrap();
        let after = json(&store.snapshot());
        assert_ne!(before, after);
        for _ in 0..2 {
            store.undo().unwrap();
            assert_eq!(json(&store.snapshot()), before);
            store.redo().unwrap();
            assert_eq!(json(&store.snapshot()), after);
        }
    }
}
