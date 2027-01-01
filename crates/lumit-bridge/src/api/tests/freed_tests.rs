use super::group_clock_tests::keyed;
use super::*;
use crate::api::composition::layer_edit::BridgeLayerEdit;
use crate::api::layer::{BridgeLayerSwitch, BridgeTransformProp};
use lumit_core::anim::SideInterp;
use lumit_core::model::TransformProp;
use lumit_core::ops::Op;

const FRAME: i64 = 45;

struct Scene {
    project: ProjectReference,
    comp: CompositionReference,
    rig: LayerReference,
    child: LayerReference,
}

fn place(layer: &LayerReference, values: &[(BridgeTransformProp, f64)]) {
    for (prop, value) in values {
        layer
            .set_transform(*prop, BridgeScalar::Static(*value))
            .expect("placed");
    }
}

fn moves(layer: &LayerReference, prop: TransformProp, pairs: [(i64, f64); 2]) {
    layer
        .commit(Op::SetTransformProperty {
            comp: layer.comp_id,
            layer: layer.layer_id,
            prop,
            animation: keyed(SideInterp::Linear, pairs).animation,
        })
        .expect("keyed");
}

fn scene(deep: bool, rig_moves: bool, child_moves: bool) -> Scene {
    use BridgeTransformProp::*;
    let project = LumitBridgeState::new_project(None).expect("a new project");
    let comp = project
        .new_composition("Scene".into(), None)
        .expect("a comp");
    let boss = comp.add_null_layer(None).expect("a null");
    let rig = comp.add_solid_layer(None).expect("a solid");
    let child = comp.add_solid_layer(None).expect("a solid");
    if deep {
        for layer in [&boss, &rig, &child] {
            layer
                .set_switch(BridgeLayerSwitch::ThreeD, true)
                .expect("3D");
        }
        place(&rig, &[(PositionZ, 120.0), (RotationY, 25.0)]);
    }
    place(&boss, &[(PositionX, 300.0), (Rotation, 15.0)]);
    place(&rig, &[(PositionY, 200.0), (Rotation, 40.0)]);
    place(&rig, &[(ScaleX, 150.0), (ScaleY, 150.0)]);
    rig.set_parent(Some(boss.layer_id), 0).expect("parented");
    child.set_parent(Some(rig.layer_id), 0).expect("parented");
    if rig_moves {
        moves(&rig, TransformProp::PositionX, [(0, 0.0), (3, 500.0)]);
        moves(&rig, TransformProp::Rotation, [(0, 0.0), (3, 90.0)]);
    }
    if child_moves {
        moves(&child, TransformProp::PositionX, [(0, 10.0), (3, 90.0)]);
    }
    project.note_playhead(comp.id, FRAME);
    Scene {
        project,
        comp,
        rig,
        child,
    }
}

fn check(scene: &Scene, way: &str, remove: impl FnOnce(&Scene)) {
    let Scene {
        project,
        child,
        rig,
        comp,
    } = scene;
    let before = child.document().expect("a document");
    child.set_parent(None, FRAME).expect("freed by hand");
    let by_hand = child.item().expect("the child").transform.clone();
    assert_ne!(by_hand, {
        let was = before.comp(comp.id).expect("the comp");
        let was = was.layers.iter().find(|l| l.id == child.layer_id);
        was.expect("the child").transform.clone()
    });
    project.undo().expect("undone");
    assert_eq!(*child.document().expect("a document"), *before);

    remove(scene);
    assert!(rig.item().is_err(), "{way} removes the parent");
    let now = child.item().expect("the child");
    assert_eq!(now.parent, None, "{way}");
    assert_eq!(now.transform, by_hand, "{way}");
    project.undo().expect("undone");
    assert_eq!(*child.document().expect("a document"), *before, "{way}");
}

#[test]
fn deleting_a_parent_leaves_its_layers_as_unparenting_does() {
    for (deep, rig_moves, child_moves) in [
        (false, false, false),
        (false, true, false),
        (false, true, true),
        (true, false, false),
        (true, true, false),
        (true, false, true),
        (true, true, true),
    ] {
        let scene = scene(deep, rig_moves, child_moves);
        check(&scene, "Delete", |s| s.rig.delete().expect("deleted"));
        let spare = scene.comp.add_null_layer(None).expect("a null");
        check(&scene, "Deleting several", |s| {
            let both = vec![s.rig.layer_id, spare.layer_id];
            let done = s.comp.edit_layers(both, BridgeLayerEdit::Remove, None);
            done.expect("deleted");
        });
        check(&scene, "Deleting its item", |s| {
            let item = s.rig.get_source_item().expect("read").expect("a solid");
            item.delete().expect("deleted");
        });
        let group = scene
            .comp
            .group_layers(vec![scene.rig.layer_id], "Set".into())
            .expect("grouped");
        check(&scene, "Deleting its group", |s| {
            s.comp.delete_layer_group(group).expect("deleted");
        });
    }
}

#[test]
fn a_layer_deleted_with_its_parent_changes_nothing_else() {
    let scene = scene(false, true, false);
    let after = scene.comp.add_solid_layer(None).expect("a solid");
    let own = after.set_parent(Some(scene.child.layer_id), 0);
    own.expect("parented");
    let before = scene.comp.document().expect("a document");
    let was = after.item().expect("the layer").transform;
    after.set_parent(None, FRAME).expect("freed by hand");
    let by_hand = after.item().expect("the layer").transform;
    scene.project.undo().expect("undone");

    let both = vec![scene.rig.layer_id, scene.child.layer_id];
    let done = scene.comp.edit_layers(both, BridgeLayerEdit::Remove, None);
    done.expect("deleted");
    assert_eq!(after.item().expect("the layer").transform, by_hand);
    scene.project.undo().expect("undone");
    assert_eq!(*scene.comp.document().expect("a document"), *before);

    scene.rig.delete().expect("deleted");
    let left = after.item().expect("the layer");
    assert_eq!(left.parent, Some(scene.child.layer_id));
    assert_eq!(left.transform, was);
}

#[test]
fn a_row_emptied_of_its_clips_leaves_its_layers_in_place() {
    let (project, comp, row, _) = cut_row(1);
    use BridgeTransformProp::*;
    place(&row, &[(PositionX, 300.0), (Rotation, 40.0)]);
    let child = comp.add_solid_layer(None).expect("a solid");
    child.set_parent(Some(row.layer_id), 0).expect("parented");
    moves(&row, TransformProp::PositionY, [(0, 0.0), (3, 500.0)]);
    project.note_playhead(comp.id, FRAME);
    let clip = row.get_clips().expect("clips")[0].id;
    let scene = Scene {
        project,
        comp,
        rig: row,
        child,
    };
    check(&scene, "Moving its last clip off", |s| {
        s.rig.move_clip(clip, None, 10, false).expect("moved");
    });
}
