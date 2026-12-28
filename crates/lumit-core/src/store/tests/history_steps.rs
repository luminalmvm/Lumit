use super::*;

#[test]
fn a_locked_layer_refuses_every_family_of_edit() {
    let (store, comp, layer) = doc_with_layer();
    lock(&store, comp, layer, true);

    let refused: Vec<Op> = vec![
        Op::SetLayerVolume {
            comp,
            layer,
            animation: crate::anim::Animation::Static(0.0),
            slot: None,
        },
        Op::SetLayerEffects {
            comp,
            layer,
            effects: Vec::new(),
        },
        Op::SetLayerVisible {
            comp,
            layer,
            visible: false,
        },
        Op::SetLayerBlend {
            comp,
            layer,
            blend: BlendMode::Multiply,
        },
        Op::SetLayerMasks {
            comp,
            layer,
            masks: Vec::new(),
        },
        Op::RemoveLayer { comp, layer },
        Op::ReorderLayer {
            comp,
            layer,
            new_index: 0,
        },
    ];
    for op in refused {
        assert_eq!(
            store.commit(op.clone()),
            Err(OpError::LayerLocked),
            "{op:?} must be refused while the layer is locked"
        );
    }
}

/// **Lock protects the work, not the housekeeping.** The lock itself has to
/// be accepted or it could never be undone; shy is a filter on the
/// Timeline's list and the label is a colour, and neither changes a pixel
/// or a frame.
#[test]
fn a_locked_layer_still_takes_the_lock_the_shy_flag_and_its_label() {
    let (store, comp, layer) = doc_with_layer();
    lock(&store, comp, layer, true);

    store
        .commit(Op::SetLayerShy {
            comp,
            layer,
            shy: true,
        })
        .expect("shy is a view filter, not an edit to the work");
    store
        .commit(Op::SetLayerLabel {
            comp,
            layer,
            label: 3,
        })
        .expect("a label colour is housekeeping");
    lock(&store, comp, layer, false);
    store
        .commit(Op::RenameLayer {
            comp,
            layer,
            name: "Unlocked".into(),
        })
        .expect("an unlocked layer edits again");
}

/// **Undo still works across a lock**, which is the property that makes the
/// guard safe to put in the applier at all: an edit can only have been made
/// while the layer was unlocked, so walking backwards always meets the
/// unlock before it meets the edit.
#[test]
fn undo_walks_back_past_a_lock_to_the_edit_beneath_it() {
    let (store, comp, layer) = doc_with_layer();
    store
        .commit(Op::RenameLayer {
            comp,
            layer,
            name: "Edited".into(),
        })
        .expect("edit while unlocked");
    lock(&store, comp, layer, true);

    store.undo().expect("undo the lock");
    // …and then past the edit, which is only reachable because the layer is
    // unlocked again by the time the inverse is applied.
    store.undo().expect("undo the edit under it");
    let doc = store.snapshot();
    let l = &doc.comp(comp).expect("comp").layers[0];
    assert!(!l.switches.locked, "the lock came off first");
    assert_ne!(l.name, "Edited", "and the edit under it came back out");
}

/// The claim the block tools rest on: several ops committed inside a group
/// undo together, and one undo puts every one of them back. Fails without
/// the group — each `commit` would be its own step, so a stretch that
/// touched three curves would need three presses of Ctrl-Z.
#[test]
fn a_group_of_commits_is_one_undo_step() {
    let initial = Document::new();
    let initial_json = json(&initial);
    let store = DocumentStore::new(initial);
    let (ops, _) = scripted_ops(&store.snapshot());
    let committed = ops.len();

    store.begin_undo_group();
    for op in ops {
        store.commit(op).unwrap();
    }
    store.end_undo_group();

    assert_eq!(
        store.journal_ops().len(),
        1,
        "{committed} ops folded into one step"
    );
    assert!(store.undo().unwrap().is_some(), "the one step undoes");
    assert_eq!(
        json(&store.snapshot()),
        initial_json,
        "and it puts the whole gesture back"
    );
    assert!(!store.can_undo(), "there is nothing under it");
}

/// Nesting: a helper that groups on its own account inside a caller that
/// already has must not close the caller's group early. The fold happens
/// when the outermost one ends.
#[test]
fn nested_groups_fold_at_the_outermost_end() {
    let store = DocumentStore::new(Document::new());
    let (ops, _) = scripted_ops(&store.snapshot());

    store.begin_undo_group();
    let mut ops = ops.into_iter();
    store.commit(ops.next().unwrap()).unwrap();
    store.begin_undo_group();
    store.commit(ops.next().unwrap()).unwrap();
    store.end_undo_group();
    assert!(
        !store.can_undo(),
        "the inner end did not close the outer group"
    );
    for op in ops {
        store.commit(op).unwrap();
    }
    store.end_undo_group();

    assert_eq!(store.journal_ops().len(), 1, "one step for the whole nest");
}

/// Unbalanced calls are survivable rather than fatal: this is reached from
/// the frontend across FFI, where docs/14 §2 forbids panicking.
#[test]
fn ending_a_group_that_was_never_begun_does_nothing() {
    let store = DocumentStore::new(Document::new());
    store.end_undo_group();
    let (ops, _) = scripted_ops(&store.snapshot());
    let committed = ops.len();
    for op in ops {
        store.commit(op).unwrap();
    }
    assert_eq!(
        store.journal_ops().len(),
        committed,
        "ordinary commits are unaffected"
    );
}

#[test]
fn the_history_list_names_the_ops_it_was_given() {
    let store = DocumentStore::new(Document::new());
    let (ops, _) = scripted_ops(&store.snapshot());
    let expected: Vec<&'static str> = ops.iter().map(Op::name).collect();
    for op in ops {
        store.commit(op).unwrap();
    }

    let listed: Vec<String> = store.history().iter().map(|e| e.name.to_string()).collect();
    assert_eq!(listed, expected, "one named row per committed op, in order");
    assert!(store.history().iter().all(|e| !e.undone));
    assert_eq!(store.applied_steps(), expected.len());

    store.undo().unwrap();
    let after = store.history();
    assert_eq!(
        after.len(),
        expected.len(),
        "an undone step is still listed"
    );
    assert_eq!(after.last().map(|e| &*e.name), expected.last().copied());
    assert!(after.last().is_some_and(|e| e.undone));
    assert_eq!(store.applied_steps(), expected.len() - 1);

    store
        .commit(Op::SetAntiAliasing {
            anti_aliasing: AntiAliasing::Off,
        })
        .unwrap();
    let listed = store.history();
    assert_eq!(listed.len(), expected.len());
    assert_eq!(listed.last().map(|e| &*e.name), Some("Set anti-aliasing"));
}

#[test]
fn jumping_to_a_history_index_restores_that_state() {
    let store = DocumentStore::new(Document::new());
    let (ops, _) = scripted_ops(&store.snapshot());
    let total = ops.len();
    let mut states = vec![json(&store.snapshot())];
    for op in ops {
        store.commit(op).unwrap();
        states.push(json(&store.snapshot()));
    }

    for target in [0, 3, total, 1] {
        store.jump_to(target).unwrap();
        assert_eq!(store.applied_steps(), target);
        assert_eq!(
            json(&store.snapshot()),
            states[target],
            "jumping to {target} steps applied restores that document"
        );
        assert_eq!(
            store.history().iter().filter(|e| e.undone).count(),
            total - target,
            "the rows past the jump are the undone ones"
        );
    }

    store.jump_to(total + 50).unwrap();
    assert_eq!(store.applied_steps(), total);
}

/// **Trim comp to work area**: the comp becomes the work area, and
/// everything on the timeline slides back with it. Nothing is deleted, and
/// one undo puts the whole comp back exactly — including the work area,
/// which is why the batch clears it first.
#[test]
fn trimming_a_comp_to_its_work_area_round_trips() {
    let store = DocumentStore::new(Document::new());
    let mut comp = test_comp();
    let comp_id = comp.id;
    let inside = test_layer(Uuid::now_v7());
    let inside_id = inside.id;
    let mut outside = test_layer(Uuid::now_v7());
    outside.in_point = t(20, 1);
    outside.out_point = t(25, 1);
    let outside_id = outside.id;
    comp.layers = vec![inside, outside];
    comp.markers = vec![crate::markers::Marker::user(
        Uuid::now_v7(),
        Rational::new(4, 1).unwrap(),
    )];
    let key = |at: i64, value: f64| crate::anim::Keyframe {
        time: Rational::new(at, 1).unwrap(),
        value,
        interp_in: crate::anim::SideInterp::Linear,
        interp_out: crate::anim::SideInterp::Linear,
    };
    comp.master_keys = Some(crate::anim::Animation::Keyframed(vec![key(4, -6.0)]));
    comp.beat_grid = Some(crate::markers::BeatGrid::new(120.0, Rational::ONE));
    let mut retime = crate::anim::Property::fixed(0.0);
    retime.animation = crate::anim::Animation::Keyframed(vec![key(2, 3.0), key(8, 6.0)]);
    comp.groups = vec![crate::group::LayerGroup {
        id: Uuid::now_v7(),
        name: "Group".into(),
        label: 0,
        position: None,
        pass_through: false,
        retime: Some(retime),
        members: vec![inside_id],
        effects: Vec::new(),
    }];
    comp.work_area = Some((t(2, 1), t(12, 1)));
    store
        .commit(Op::AddItem {
            index: 0,
            item: Box::new(ProjectItem::Composition(comp.into())),
        })
        .unwrap();
    let before = json(&store.snapshot());

    store
        .commit(Op::TrimCompToWorkArea { comp: comp_id })
        .unwrap();

    let doc = store.snapshot();
    let c = doc.comp(comp_id).unwrap();
    assert_eq!(c.duration, Duration(Rational::new(10, 1).unwrap()));
    assert_eq!(c.work_area, None, "the trimmed comp is its own work area");
    let layer = |c: &Composition, id: Uuid| c.layers.iter().find(|l| l.id == id).cloned().unwrap();
    let moved = layer(c, inside_id);
    assert_eq!(moved.in_point, t(-2, 1), "the layer slid back by the start");
    assert_eq!(moved.out_point, t(8, 1));
    assert_eq!(moved.start_offset, t(-2, 1), "so its keyframes came too");
    assert_eq!(
        layer(c, outside_id).in_point,
        t(18, 1),
        "a layer outside the work area is kept, not deleted"
    );
    assert_eq!(
        c.markers[0].time,
        t(2, 1),
        "markers travel with the picture"
    );
    assert_eq!(
        c.start_timecode(),
        t(2, 1),
        "the clock still reads what it read: the first frame is 2 s"
    );

    let Some(crate::anim::Animation::Keyframed(keys)) = &c.master_keys else {
        panic!("the master keys stay");
    };
    assert_eq!(keys[0], key(2, -6.0));
    let grid = c.beat_grid.unwrap();
    assert_eq!(grid.phase, Rational::new(-1, 1).unwrap());
    let crate::anim::Animation::Keyframed(keys) = &c.groups[0].retime.as_ref().unwrap().animation
    else {
        panic!("the group's Retime stays");
    };
    assert_eq!(keys, &[key(0, 1.0), key(6, 4.0)]);

    store.undo().unwrap();
    assert_eq!(json(&store.snapshot()), before, "one undo puts it all back");
    store.redo().unwrap();
    assert_eq!(
        store.snapshot().comp(comp_id).unwrap().duration,
        Duration(Rational::new(10, 1).unwrap())
    );
}

fn doc_with_node_graph() -> (DocumentStore, Uuid, crate::comp_graph::CompGraph) {
    let seed = crate::comp_graph::CompGraph::new_with_output();
    let mut comp = test_comp();
    let comp_id = comp.id;
    comp.graph = Some(seed.clone());
    let store = DocumentStore::new(Document::new());
    store
        .commit(Op::AddItem {
            index: 0,
            item: Box::new(ProjectItem::Composition(comp.into())),
        })
        .expect("the node graph goes in");
    (store, comp_id, seed)
}

fn graph_of(store: &DocumentStore, comp: Uuid) -> crate::comp_graph::CompGraph {
    store
        .snapshot()
        .comp(comp)
        .and_then(|c| c.graph.clone())
        .expect("the comp is a node graph")
}

#[test]
fn a_graph_still_edits_when_an_input_it_wires_has_gone() {
    use crate::comp_graph::{
        CompGraph, GraphEdge, GraphInput, GraphNode, InputKind, NODE_GRAPH, VALUE_PORT,
    };
    let (store, inner_id, plain) = doc_with_node_graph();
    let mut inner = plain.clone();
    inner.nodes.push(GraphNode::Input {
        id: Uuid::now_v7(),
        input: GraphInput {
            id: "amount".into(),
            label: "Amount".into(),
            kind: InputKind::Number,
            default: [1.0, 0.0, 0.0, 1.0],
            min: 0.0,
            max: 10.0,
            unit: crate::fx::params::Unit::Raw,
            preview: None,
        },
    });
    let mut outer = CompGraph::new_with_output();
    let mut nest = crate::fx::builtins::instantiate(NODE_GRAPH).unwrap();
    crate::fx::effects::node_graph::bind(&mut nest, inner_id, &inner);
    let driver = crate::fx::builtins::instantiate("wiggle").unwrap();
    let wire = GraphEdge {
        from: driver.id,
        from_port: VALUE_PORT.id.into(),
        to: nest.id,
        to_port: "amount".into(),
    };
    outer.nodes.extend([nest, driver].map(GraphNode::Fx));
    outer.edges.push(wire.clone());
    let mut comp = test_comp();
    let outer_id = comp.id;
    comp.graph = Some(CompGraph::new_with_output());
    store
        .commit(Op::AddItem {
            index: 0,
            item: Box::new(ProjectItem::Composition(comp.into())),
        })
        .unwrap();
    let set = |comp, graph: &CompGraph| {
        store.commit(Op::SetCompGraph {
            comp,
            graph: Box::new(graph.clone()),
        })
    };
    assert!(outer.validate(Some(&store.snapshot())).is_err());
    set(inner_id, &inner).unwrap();
    set(outer_id, &outer).unwrap();
    set(inner_id, &plain).unwrap();

    outer.layout.push((wire.to, [10.0, 0.0]));
    set(outer_id, &outer).expect("a box still moves");
    outer.edges.clear();
    set(outer_id, &outer).expect("the wire comes off");
    for _ in 0..3 {
        store.undo().expect("undo applies");
    }
    assert_eq!(graph_of(&store, inner_id), inner);
    outer.edges.push(wire);
    set(outer_id, &outer).expect("the socket is back");
}

/// **A node graph has no layers, and the engine says so** (§1.1). The guard
/// sits beside the lock's, so a `Batch` is refused through its members and
/// the document is left exactly as it was.
#[test]
fn a_layer_op_on_a_node_graph_is_refused_and_so_is_a_graph_on_a_layer_comp() {
    use crate::comp_graph::{CompGraph, GraphNode};

    let (store, comp_id, seed) = doc_with_node_graph();
    let before = json(&store.snapshot());

    let add = || Op::AddLayer {
        comp: comp_id,
        index: 0,
        layer: Box::new(test_layer(Uuid::now_v7())),
    };
    assert_eq!(
        store.commit(add()),
        Err(crate::ops::OpError::CompIsNodeGraph)
    );
    assert_eq!(
        store.commit(Op::Batch { ops: vec![add()] }),
        Err(crate::ops::OpError::CompIsNodeGraph),
        "a batch is guarded through its members"
    );
    assert_eq!(json(&store.snapshot()), before, "nothing was swapped");

    let (layers, layer_comp, _) = doc_with_layer();
    let before = json(&layers.snapshot());
    assert_eq!(
        layers.commit(Op::SetCompGraph {
            comp: layer_comp,
            graph: Box::new(CompGraph::new_with_output()),
        }),
        Err(crate::ops::OpError::CompIsNodeGraph)
    );
    assert_eq!(json(&layers.snapshot()), before);

    store
        .commit(Op::SetCompBackground {
            comp: comp_id,
            background: LinearColour([0.5, 0.5, 0.5, 1.0]),
        })
        .expect("a background is not a layer");
    assert_eq!(graph_of(&store, comp_id), seed);
    let _ = GraphNode::Output { id: Uuid::now_v7() };
}

/// **Undo symmetry over a scripted run of graph edits** (§7 test 12): every
/// step walked back leaves the document byte for byte as it started.
///
/// A tiny deterministic sequence rather than a random one, so a failure is
/// the same failure on every machine.
#[test]
fn a_run_of_graph_edits_undoes_back_to_where_it_started() {
    use crate::comp_graph::{CompGraph, GraphEdge, GraphNode};
    use crate::graph::{INPUT_PORT, OUTPUT_PORT};

    let (store, comp_id, seed) = doc_with_node_graph();
    let out_id = seed.output_id().expect("the seeded Output");
    let start = json(&store.snapshot());

    // A small linear congruential generator: the same run every time, on
    // every machine, with no crate for it.
    let mut state: u32 = 0x1234_5678;
    let mut next = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        state >> 16
    };

    let names = ["blur", "invert", "wiggle", "merge", "exposure"];
    let mut graph = seed.clone();
    let mut steps = 0;
    for _ in 0..12 {
        let roll = next() as usize;
        let mut candidate = graph.clone();
        match roll % 3 {
            0 => {
                let name = names[roll % names.len()];
                let inst = crate::fx::builtins::instantiate(name).expect("the catalogue knows it");
                let id = inst.id;
                candidate.nodes.insert(0, GraphNode::Fx(inst));
                candidate.layout.push((id, [roll as f64 % 500.0, 20.0]));
                if name != "wiggle" && candidate.wire_into(out_id, INPUT_PORT.id).is_none() {
                    candidate.edges.push(GraphEdge {
                        from: id,
                        from_port: OUTPUT_PORT.id.to_owned(),
                        to: out_id,
                        to_port: INPUT_PORT.id.to_owned(),
                    });
                }
            }
            1 => {
                if let Some(place) = candidate.layout.first_mut() {
                    place.1[0] += 10.0;
                }
            }
            _ => {
                let id = candidate.nodes.first().map(GraphNode::id);
                if let Some(id) = id {
                    if candidate.exposed.contains(&id) {
                        candidate.exposed.retain(|held| *held != id);
                    } else {
                        candidate.exposed.push(id);
                    }
                }
            }
        }
        if candidate.validate(Some(&store.snapshot())).is_err() {
            continue;
        }
        store
            .commit(Op::SetCompGraph {
                comp: comp_id,
                graph: Box::new(candidate.clone()),
            })
            .expect("a validated graph is accepted");
        graph = candidate;
        steps += 1;
    }
    assert!(steps > 4, "the run has to actually edit something");
    assert_ne!(graph_of(&store, comp_id), seed, "and change the graph");

    for _ in 0..steps {
        store.undo().expect("undo applies");
    }
    assert_eq!(
        json(&store.snapshot()),
        start,
        "every step walked back leaves the document as it began"
    );
    let _: CompGraph = graph;
}
