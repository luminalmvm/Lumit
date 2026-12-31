use super::*;
use crate::anim::Animation;
use crate::fx::builtins::instantiate;
use crate::fx::catalogue::BUILTIN_DEFS;
use crate::fx::registry::EffectDef;
use crate::fx::schema::{CostClass, EffectSchema, EffectTraits, FxCategory, MatteRole, Roi};
use crate::graph::{Edge, InputRef, LayerGraph, NodeRef, OutputRef};

struct LateDef;

impl EffectDef for LateDef {
    fn schema(&self) -> &'static EffectSchema {
        static SCHEMA: EffectSchema = EffectSchema {
            match_name: "ofx:test.core.late",
            label: "Registered",
            version: 1,
            category: FxCategory::Utility,
            traits: EffectTraits {
                cost: CostClass::Heavy,
                roi: Roi::FullFrame,
                temporal: &[0],
                premultiplied: true,
                seeded: false,
                beat_input: false,
            },
            params: &[],
            groups: &[],
            enabled_when: &[],
            matte: MatteRole::None,
        };
        &SCHEMA
    }
}

fn two_comps() -> (Document, Vec<(Uuid, Uuid)>) {
    let mut doc = Document::new();
    let mut layers = Vec::new();
    for _ in 0..2 {
        let mut comp = test_comp();
        comp.layers = (0..3).map(|_| test_layer(Uuid::now_v7())).collect();
        layers.extend(comp.layers.iter().map(|l| (comp.id, l.id)));
        doc.items.push(ProjectItem::Composition(comp.into()));
    }
    (doc, layers)
}

fn edits(layers: &[(Uuid, Uuid)], round: u8) -> Vec<Op> {
    let mut ops = Vec::new();
    for &(comp, layer) in layers {
        ops.push(Op::RenameLayer {
            comp,
            layer,
            name: format!("Round {round}"),
        });
        ops.push(Op::SetLayerLabel {
            comp,
            layer,
            label: round,
        });
        ops.push(Op::Batch {
            ops: vec![
                Op::ReorderLayer {
                    comp,
                    layer,
                    new_index: usize::from(round) % 3,
                },
                Op::SetTransformProperty {
                    comp,
                    layer,
                    prop: TransformProp::PositionX,
                    animation: Animation::Static(f64::from(round)),
                },
            ],
        });
    }
    ops
}

#[test]
fn a_group_makes_the_same_documents_as_its_edits_alone() {
    let (doc, layers) = two_comps();
    let (comp, layer) = layers[1];
    let remove = Op::RemoveLayer { comp, layer };
    let mut ops = edits(&layers, 0);
    ops.extend(edits(&layers, 1));
    ops.extend([remove.clone(), remove]);
    ops.extend(edits(&layers, 2));

    let alone = DocumentStore::new(doc.clone());
    let store = DocumentStore::new(doc);
    let mut held = Vec::new();
    let mut known = Vec::new();
    store.begin_undo_group();
    for (i, op) in ops.into_iter().enumerate() {
        if i == 20 {
            for s in [&store, &alone] {
                s.set_ui_state(Some(serde_json::json!("moved")));
            }
        }
        assert_eq!(store.commit(op.clone()).is_ok(), alone.commit(op).is_ok());
        let now = store.snapshot();
        let text = json(&now);
        assert_eq!(text, json(&alone.snapshot()), "edit {i}");
        match i % 7 {
            0 => held.push((text, now)),
            3 => known.push((text, Arc::downgrade(&now))),
            _ => {}
        }
        for (text, doc) in &known {
            if let Some(doc) = doc.upgrade() {
                assert_eq!(&json(&doc), text, "a document still known never changes");
            }
        }
    }
    store.end_undo_group();
    for (text, doc) in &held {
        assert_eq!(&json(doc), text, "a document being read never changes");
    }

    let after = json(&store.snapshot());
    store.undo().unwrap();
    while alone.undo().unwrap().is_some() {}
    assert_eq!(json(&store.snapshot()), json(&alone.snapshot()));
    assert!(!store.can_undo(), "one step for the group");
    store.redo().unwrap();
    assert_eq!(json(&store.snapshot()), after);
}

#[test]
fn a_wire_stays_when_its_effect_is_found_while_a_group_is_open() {
    let (mut doc, layers) = two_comps();
    let (comp, layer) = layers[0];
    let mut late = instantiate("blur").unwrap();
    late.effect.match_name = LateDef.schema().match_name.into();
    let wiggle = instantiate("wiggle").unwrap();
    let wire = Edge {
        from: OutputRef::Driver {
            node: wiggle.id,
            port: "value".into(),
        },
        to: InputRef::Param {
            node: NodeRef::Effect(late.id),
            port: "radius".into(),
        },
    };
    doc.comp_mut(comp).unwrap().layers[0].graph = LayerGraph {
        nodes: vec![wiggle],
        edges: vec![wire.clone()],
        ..LayerGraph::default()
    };
    let store = DocumentStore::new(doc);
    let label = |label| {
        let op = Op::SetLayerLabel { comp, layer, label };
        store.commit(op).unwrap();
    };

    store.begin_undo_group();
    label(1);
    store
        .commit(Op::SetLayerEffects {
            comp,
            layer,
            effects: vec![late],
        })
        .unwrap();
    assert!(BUILTIN_DEFS.register(&LateDef));
    label(2);
    store.end_undo_group();

    let doc = store.snapshot();
    assert_eq!(doc.comp(comp).unwrap().layers[0].graph.edges, [wire]);
}

#[test]
fn a_group_is_taken_back_whole_or_not_at_all() {
    let (doc, layers) = two_comps();
    let before = json(&doc);
    let store = DocumentStore::new(doc);
    let edit = || {
        store.begin_undo_group();
        for op in edits(&layers, 1) {
            store.commit(op).unwrap();
        }
    };

    edit();
    store.abandon_undo_group().unwrap();
    assert_eq!(json(&store.snapshot()), before);
    assert!(!store.can_undo());

    edit();
    let mut without_first = Document::clone(&store.snapshot());
    without_first.items.remove(0);
    store.replace_document(without_first);
    let left = json(&store.snapshot());
    assert!(store.abandon_undo_group().is_err());
    assert_eq!(json(&store.snapshot()), left, "nothing is half taken back");
    assert!(
        store.can_undo(),
        "the edits are still there to undo by hand"
    );
}
