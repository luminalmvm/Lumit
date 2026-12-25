//! Layer groups end to end: grouping, ungrouping, undo, the refusals,
//! and the promise that a project saved before groups existed re-saves
//! byte-identical.
//!
//! Driven through [`DocumentStore`] rather than `apply` directly, because the
//! journal is half the claim: a group is one undo step, and undoing it must put
//! the group back in the slot it came out of.

// A test asserts by panicking; the engine's no-panic rule is about the engine
// (the same allow every other integration test in the workspace carries).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_core::group::{drawn_members, group_of, GroupPosition, LayerGroup};
use lumit_core::model::{
    BlendMode, Composition, Document, Layer, LayerKind, LinearColour, ProjectItem, Switches,
    TransformGroup,
};
use lumit_core::time::{CompTime, Duration, FrameRate, Rational};
use lumit_core::{ops::Op, ops::OpError, store::DocumentStore};
use uuid::Uuid;

fn secs(n: i64) -> CompTime {
    CompTime(Rational::new(n, 1).unwrap())
}

fn layer(name: &str) -> Layer {
    Layer {
        id: Uuid::now_v7(),
        name: name.into(),
        kind: LayerKind::Null,
        in_point: secs(0),
        out_point: secs(4),
        start_offset: secs(0),
        transform: TransformGroup::default(),
        matte: None,
        parent: None,
        label: 0,
        markers: Vec::new(),
        volume_db: lumit_core::anim::Property::zero(),
        pan: lumit_core::anim::Property::zero(),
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
        blend: BlendMode::Normal,
        masks: Vec::new(),
        paint: Vec::new(),
        puppet: None,
        effects: Vec::new(),
        styles: Vec::new(),
        graph: Default::default(),
        switches: Switches::default(),
        extra: serde_json::Map::new(),
    }
}

fn doc_with_four() -> (Document, Uuid, Vec<Uuid>) {
    let layers: Vec<Layer> = ["a", "b", "c", "d"].iter().map(|n| layer(n)).collect();
    let ids: Vec<Uuid> = layers.iter().map(|l| l.id).collect();
    let comp = Composition {
        graph: None,
        id: Uuid::now_v7(),
        name: "Comp 1".into(),
        width: 1920,
        height: 1080,
        frame_rate: FrameRate::new(25, 1).unwrap(),
        duration: Duration(Rational::new(10, 1).unwrap()),
        background: LinearColour::BLACK,
        work_area: None,
        layers,
        groups: Vec::new(),
        markers: Vec::new(),
        motion_blur: Default::default(),
        master_volume_db: 0.0,
        master_keys: None,
        master_automation: Default::default(),
        loudness_target: None,
        lighting: Default::default(),
        blending: Default::default(),
        sound_mix: false,
        beat_grid: None,
        extra: serde_json::Map::new(),
    };
    let comp_id = comp.id;
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Composition(comp.into()));
    (doc, comp_id, ids)
}

fn group_of_ids(name: &str, members: &[Uuid]) -> Box<LayerGroup> {
    Box::new(LayerGroup {
        id: Uuid::now_v7(),
        name: name.into(),
        label: 0,
        position: None,
        pass_through: false,
        retime: None,
        members: members.to_vec(),
        effects: Vec::new(),
    })
}

#[test]
fn repeated_group_copy_undo_keeps_the_inverse_bounded() {
    use lumit_core::{group::order::GroupOrder, ops::apply};
    let (mut doc, comp, ids) = doc_with_four();
    let group = group_of_ids("Band", &ids[1..3]);
    let id = group.id;
    apply(
        &mut doc,
        &Op::GroupLayers {
            comp,
            index: 0,
            group,
        },
    )
    .unwrap();
    let position = |parent, index| GroupPosition {
        parent: Some(parent),
        index,
    };
    let mut child = group_of_ids("Detail", &[]);
    let child_id = child.id;
    child.position = Some(position(id, 0));
    apply(
        &mut doc,
        &Op::GroupLayers {
            comp,
            index: 1,
            group: child,
        },
    )
    .unwrap();
    apply(
        &mut doc,
        &Op::MoveGroupEntries {
            comp,
            entries: vec![ids[1]],
            position: position(child_id, 0),
        },
    )
    .unwrap();
    let mut empty = group_of_ids("Empty", &[]);
    empty.position = Some(position(child_id, 1));
    apply(
        &mut doc,
        &Op::GroupLayers {
            comp,
            index: 2,
            group: empty,
        },
    )
    .unwrap();
    let source_layer = &mut doc.comp_mut(comp).unwrap().layers[1];
    source_layer.parent = Some(ids[0]);
    source_layer.switches.locked = true;
    let link = Uuid::now_v7();
    let clips = [0, 1].map(|at| {
        let time = |t| lumit_core::time::Rational::new(t, 1).unwrap();
        let source = lumit_core::sequence::ClipSource::Footage(Uuid::now_v7());
        let mut clip = lumit_core::sequence::Clip::new(source, time(0), time(1), time(at), time(1));
        clip.link = Some(link);
        clip
    });
    source_layer.kind = LayerKind::Sequence {
        clips: clips.to_vec().into(),
    };
    let before = doc.clone();
    let (copy_id, mut copy) =
        GroupOrder::duplicate_group(doc.comp(comp).unwrap(), id, |_, _| {}).unwrap();
    let size = serde_json::to_vec(&copy).unwrap().len();
    for _ in 0..100 {
        let inverse = apply(&mut doc, &copy).unwrap();
        let c = doc.comp(comp).unwrap();
        assert_eq!(c.layers.len(), 6);
        assert_eq!(c.layers.iter().filter(|l| l.switches.locked).count(), 2);
        let order = GroupOrder::read(c).unwrap();
        let child_copy = order.siblings(Some(copy_id)).unwrap()[0];
        let children = order.siblings(Some(child_copy)).unwrap();
        assert_eq!(children.len(), 2);
        assert_ne!(children[0], ids[1]);
        assert!(order.siblings(Some(children[1])).unwrap().is_empty());
        let layer_copy = c.layers.iter().find(|l| l.id == children[0]).unwrap();
        assert_eq!(layer_copy.parent, Some(ids[0]));
        assert!(layer_copy.switches.locked);
        assert_eq!(layer_copy.name, "b 2");
        let LayerKind::Sequence { clips } = &layer_copy.kind else {
            panic!("a row of clips");
        };
        assert_eq!(clips[0].link, clips[1].link);
        assert!(clips[0].link.is_some_and(|copied| copied != link));
        copy = apply(&mut doc, &inverse).unwrap();
        assert_eq!(doc, before);
        assert_eq!(serde_json::to_vec(&copy).unwrap().len(), size);
    }
}

#[test]
fn grouping_folds_a_run_and_undo_puts_it_back() {
    let (doc, comp, ids) = doc_with_four();
    let store = DocumentStore::new(doc);
    let group = group_of_ids("Lower third", &ids[1..3]);
    let group_id = group.id;

    let after = store
        .commit(Op::GroupLayers {
            comp,
            index: 0,
            group,
        })
        .expect("a run of two groups");
    let c = after.comp(comp).unwrap();
    assert_eq!(c.groups.len(), 1);
    assert_eq!(c.groups[0].name, "Lower third");
    assert_eq!(
        c.layers.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(),
        ["a", "b", "c", "d"]
    );
    let stack: Vec<Uuid> = c.layers.iter().map(|l| l.id).collect();
    assert_eq!(drawn_members(&stack, &c.groups[0]), ids[1..3].to_vec());
    assert_eq!(group_of(&stack, &c.groups, ids[2]), Some(group_id));
    assert_eq!(group_of(&stack, &c.groups, ids[0]), None);

    let undone = store.undo().unwrap().expect("the grouping is undoable");
    assert!(undone.comp(comp).unwrap().groups.is_empty());

    let redone = store.redo().unwrap().expect("and redoable");
    assert_eq!(redone.comp(comp).unwrap().groups[0].id, group_id);
    assert_eq!(
        redone.comp(comp).unwrap().groups[0].members,
        ids[1..3].to_vec()
    );
}

#[test]
fn ungrouping_leaves_every_layer_where_it_was_and_undo_restores_the_slot() {
    let (doc, comp, ids) = doc_with_four();
    let store = DocumentStore::new(doc);
    let first = group_of_ids("Plates", &ids[0..1]);
    let second = group_of_ids("Titles", &ids[2..4]);
    let (first_id, second_id) = (first.id, second.id);
    store
        .commit(Op::GroupLayers {
            comp,
            index: 0,
            group: first,
        })
        .unwrap();
    store
        .commit(Op::GroupLayers {
            comp,
            index: 1,
            group: second,
        })
        .unwrap();

    let after = store
        .commit(Op::UngroupLayers {
            comp,
            group: first_id,
        })
        .unwrap();
    let c = after.comp(comp).unwrap();
    assert_eq!(c.groups.len(), 1);
    assert_eq!(c.groups[0].id, second_id);
    assert_eq!(c.layers.len(), 4, "ungrouping deletes nothing");

    let undone = store.undo().unwrap().unwrap();
    let g = &undone.comp(comp).unwrap().groups;
    assert_eq!(
        g.iter().map(|g| g.id).collect::<Vec<_>>(),
        vec![first_id, second_id],
        "the group comes back in the slot it left"
    );
}

#[test]
fn a_scattered_selection_is_refused_and_so_is_a_second_home() {
    let (doc, comp, ids) = doc_with_four();
    let store = DocumentStore::new(doc);

    assert_eq!(
        store.commit(Op::GroupLayers {
            comp,
            index: 0,
            group: group_of_ids("Scattered", &[ids[0], ids[2]]),
        }),
        Err(OpError::InvalidGroup)
    );
    assert!(store
        .commit(Op::GroupLayers {
            comp,
            index: 0,
            group: group_of_ids("Empty", &[]),
        })
        .is_err());

    store
        .commit(Op::GroupLayers {
            comp,
            index: 0,
            group: group_of_ids("Titles", &ids[0..2]),
        })
        .unwrap();
    assert_eq!(
        store.commit(Op::GroupLayers {
            comp,
            index: 1,
            group: group_of_ids("Also titles", &ids[1..3]),
        }),
        Err(OpError::InvalidGroup)
    );
    assert_eq!(
        store.commit(Op::SetGroupName {
            comp,
            group: Uuid::now_v7(),
            name: "nobody".into(),
        }),
        Err(OpError::UnknownGroup)
    );
}

/// docs/10 §1.1: a project written before groups existed must re-save with the
/// bytes it arrived with. `groups` is skipped while empty, so an ungrouped comp
/// gains no line for it — and the flattened `extra` bag must not swallow one
/// either.
#[test]
fn a_project_with_no_groups_round_trips_byte_identical() {
    let (doc, _, _) = doc_with_four();
    let before = serde_json::to_string(&doc).unwrap();
    assert!(
        !before.contains("groups"),
        "an ungrouped comp writes no groups key: {before}"
    );
    let reloaded: Document = serde_json::from_str(&before).unwrap();
    assert_eq!(serde_json::to_string(&reloaded).unwrap(), before);
    assert!(reloaded
        .comp(
            reloaded
                .items
                .iter()
                .find_map(|i| match i {
                    ProjectItem::Composition(c) => Some(c.id),
                    _ => None,
                })
                .unwrap()
        )
        .unwrap()
        .groups
        .is_empty());
}

#[test]
fn a_headers_effect_stack_round_trips_and_survives_ungroup_undo() {
    let (doc, comp, ids) = doc_with_four();
    let store = DocumentStore::new(doc);
    let group = group_of_ids("Lower third", &ids[1..3]);
    let group_id = group.id;
    store
        .commit(Op::GroupLayers {
            comp,
            index: 0,
            group,
        })
        .unwrap();

    let blur = lumit_core::fx::builtins::instantiate("blur").expect("blur is a builtin");
    let dressed = store
        .commit(Op::SetGroupEffects {
            comp,
            group: group_id,
            effects: vec![blur.clone()],
        })
        .unwrap();
    assert_eq!(dressed.comp(comp).unwrap().groups[0].effects.len(), 1);

    let undone = store.undo().unwrap().unwrap();
    assert!(undone.comp(comp).unwrap().groups[0].effects.is_empty());
    store.redo().unwrap();

    let bare = store
        .commit(Op::UngroupLayers {
            comp,
            group: group_id,
        })
        .unwrap();
    assert!(
        bare.comp(comp).unwrap().groups.is_empty(),
        "the band is gone, and its wardrobe with it"
    );
    let restored = store.undo().unwrap().unwrap();
    let g = &restored.comp(comp).unwrap().groups[0];
    assert_eq!(g.id, group_id);
    assert_eq!(
        g.effects,
        vec![blur],
        "undoing the ungroup restores the header's stack with the band"
    );

    assert!(matches!(
        store.commit(Op::SetGroupEffects {
            comp,
            group: Uuid::now_v7(),
            effects: Vec::new(),
        }),
        Err(OpError::UnknownGroup)
    ));
}

#[test]
fn a_deleted_member_quietly_leaves_the_group() {
    let (doc, comp, ids) = doc_with_four();
    let store = DocumentStore::new(doc);
    store
        .commit(Op::GroupLayers {
            comp,
            index: 0,
            group: group_of_ids("Titles", &ids[1..3]),
        })
        .unwrap();
    let after = store
        .commit(Op::RemoveLayer {
            comp,
            layer: ids[1],
        })
        .unwrap();
    let c = after.comp(comp).unwrap();
    let stack: Vec<Uuid> = c.layers.iter().map(|l| l.id).collect();
    assert_eq!(
        drawn_members(&stack, &c.groups[0]),
        vec![ids[2]],
        "the group is one short, not broken"
    );

    let json = serde_json::to_string(&*after).unwrap();
    let reloaded: Document = serde_json::from_str(&json).unwrap();
    assert_eq!(serde_json::to_string(&reloaded).unwrap(), json);
}

#[test]
fn deleting_a_group_takes_all_it_holds_and_one_undo_brings_it_back() {
    use lumit_core::group::order::GroupOrder;
    let (doc, comp, ids) = doc_with_four();
    let store = DocumentStore::new(doc);
    let band = group_of_ids("Band", &ids[1..3]);
    let id = band.id;
    store
        .commit(Op::GroupLayers {
            comp,
            index: 0,
            group: band,
        })
        .unwrap();
    let mut detail = group_of_ids("Detail", &[]);
    let detail_id = detail.id;
    detail.position = Some(GroupPosition {
        parent: Some(id),
        index: 0,
    });
    store
        .commit(Op::GroupLayers {
            comp,
            index: 1,
            group: detail,
        })
        .unwrap();
    store
        .commit(Op::MoveGroupEntries {
            comp,
            entries: vec![ids[1]],
            position: GroupPosition {
                parent: Some(detail_id),
                index: 0,
            },
        })
        .unwrap();
    let delete = || GroupOrder::delete_group(store.snapshot().comp(comp).unwrap(), id).unwrap();

    store
        .commit(Op::SetLayerLocked {
            comp,
            layer: ids[1],
            locked: true,
        })
        .unwrap();
    let locked = store.snapshot();
    assert_eq!(store.commit(delete()), Err(OpError::LayerLocked));
    assert_eq!(*store.snapshot(), *locked, "a locked layer keeps the group");
    store
        .commit(Op::SetLayerLocked {
            comp,
            layer: ids[1],
            locked: false,
        })
        .unwrap();

    let before = store.snapshot();
    let after = store.commit(delete()).unwrap();
    let c = after.comp(comp).unwrap();
    assert!(c.groups.is_empty());
    assert_eq!(
        c.layers.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(),
        ["a", "d"]
    );
    let undone = store.undo().unwrap().unwrap();
    assert_eq!(*undone, *before, "one undo puts every layer and group back");
}

#[test]
fn a_copy_of_a_groups_top_layer_stays_in_the_group() {
    use lumit_core::group::order::GroupOrder;
    let (doc, comp, ids) = doc_with_four();
    let store = DocumentStore::new(doc);
    let mut group = group_of_ids("Pair", &ids[1..3]);
    group.position = Some(GroupPosition {
        parent: None,
        index: 1,
    });
    let group_id = group.id;
    let grouped = store
        .commit(Op::GroupLayers {
            comp,
            index: 0,
            group,
        })
        .unwrap();
    let stack_of = |c: &Composition| c.layers.iter().map(|l| l.id).collect::<Vec<_>>();
    let c = grouped.comp(comp).unwrap();
    let copy = layer("b copy");
    let copy_id = copy.id;
    let after = store
        .commit(GroupOrder::add_above(c, ids[1], copy).unwrap())
        .unwrap();
    let c = after.comp(comp).unwrap();
    let stack = stack_of(c);
    assert_eq!(stack, [ids[0], copy_id, ids[1], ids[2], ids[3]]);
    assert_eq!(group_of(&stack, &c.groups, copy_id), Some(group_id));
    assert_eq!(group_of(&stack, &c.groups, ids[0]), None);

    let sound = layer("c sound");
    let sound_id = sound.id;
    let after = store
        .commit(GroupOrder::add_below(c, ids[2], sound).unwrap())
        .unwrap();
    let c = after.comp(comp).unwrap();
    let stack = stack_of(c);
    assert_eq!(stack, [ids[0], copy_id, ids[1], ids[2], sound_id, ids[3]]);
    assert_eq!(group_of(&stack, &c.groups, sound_id), Some(group_id));
    assert_eq!(group_of(&stack, &c.groups, ids[3]), None);

    store.undo().unwrap().expect("one undo step");
    let undone = store.undo().unwrap().expect("one undo step");
    assert_eq!(undone.comp(comp).unwrap(), grouped.comp(comp).unwrap());
    let loose = GroupOrder::add_above(grouped.comp(comp).unwrap(), ids[0], layer("e"));
    assert!(matches!(loose.unwrap(), Op::AddLayer { index: 0, .. }));
}

#[test]
fn a_replaced_layer_keeps_its_place_in_the_group() {
    use lumit_core::group::order::GroupOrder;

    let (doc, comp, ids) = doc_with_four();
    let mut store = DocumentStore::new(doc);
    let commit = |store: &mut DocumentStore, ops| store.commit(Op::Batch { ops }).unwrap();
    let group = group_of_ids("Pair", &ids[1..3]);
    commit(
        &mut store,
        vec![Op::GroupLayers {
            comp,
            index: 0,
            group,
        }],
    );
    let doc = store.snapshot();
    let at = doc.comp(comp).unwrap();
    let same = at.layers[2].clone();
    commit(&mut store, GroupOrder::replace(at, ids[2], same).unwrap());
    let doc = store.snapshot();
    let at = doc.comp(comp).unwrap();
    let (new, extra) = (layer("new"), layer("extra"));
    let (new_id, extra_id) = (new.id, extra.id);
    commit(&mut store, GroupOrder::replace(at, ids[1], new).unwrap());
    let doc = store.snapshot();
    let at = doc.comp(comp).unwrap();
    let below = GroupOrder::add_beside(at, ids[2], vec![extra], 1).unwrap();
    commit(&mut store, vec![below]);

    let doc = store.snapshot();
    let at = doc.comp(comp).unwrap();
    let stack: Vec<_> = at.layers.iter().map(|l| l.id).collect();
    assert_eq!(stack, [ids[0], new_id, ids[2], extra_id, ids[3]]);
    assert_eq!(at.groups[0].members, [new_id, ids[2], extra_id]);
}
