//! Layer groups across the seam.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use super::*;
use crate::api::layer::{BridgeSpan, LayerReference};
use crate::api::project::ProjectReference;
use crate::api::state::LumitBridgeState;
use lumit_core::time::CompTime;

/// A project with one comp holding four Nulls, top of the stack first.
fn comp_with_four() -> (ProjectReference, CompositionReference, Vec<LayerReference>) {
    let project = LumitBridgeState::new_project(None).expect("a new project");
    let comp = project
        .new_composition("Scene".into(), None)
        .expect("a composition");
    // Each `add_null_layer` goes in at the top, so the stack reads newest
    // first; reversing gives the four in the order the outline shows them.
    let mut layers: Vec<LayerReference> = (0..4)
        .map(|_| comp.add_null_layer(None).expect("a null layer"))
        .collect();
    layers.reverse();
    (project, comp, layers)
}

fn ids(layers: &[LayerReference]) -> Vec<Uuid> {
    layers.iter().map(|l| l.layer_id).collect()
}

fn span(model: &BridgeCompModel, i: usize) -> (i64, i64) {
    (
        model.layers[i].info.in_frame,
        model.layers[i].info.out_frame,
    )
}

/// A new layer lands on the row it was asked for, so the menu can put one
/// directly above the layer you had selected instead of at the top.
#[test]
fn a_new_layer_lands_on_the_row_it_was_given() {
    let (_project, comp, layers) = comp_with_four();
    let all = ids(&layers);

    // Row 2 is the third layer down: the new one takes that place and the
    // rest move down under it.
    let landed = comp.add_null_layer(Some(2)).expect("a null layer");
    let stack: Vec<Uuid> = comp
        .get_layers()
        .expect("the stack")
        .iter()
        .map(|l| l.layer_id)
        .collect();
    assert_eq!(stack[2], landed.layer_id);
    assert_eq!(stack, [all[0], all[1], landed.layer_id, all[2], all[3]]);

    // No row still means the top, and a row past the end means the bottom
    // rather than an error, which is what a drop under the last layer is.
    let top = comp.add_null_layer(None).expect("a null layer");
    let bottom = comp.add_null_layer(Some(99)).expect("a null layer");
    let stack: Vec<Uuid> = comp
        .get_layers()
        .expect("the stack")
        .iter()
        .map(|l| l.layer_id)
        .collect();
    assert_eq!(stack.first(), Some(&top.layer_id));
    assert_eq!(stack.last(), Some(&bottom.layer_id));
}

#[test]
fn the_read_model_resolves_the_run_the_header_spans() {
    let (_project, comp, layers) = comp_with_four();
    let all = ids(&layers);
    let group = comp
        .group_layers(all[1..3].to_vec(), "Titles".into())
        .expect("a run of two groups");

    let model = comp.get_model().expect("the read model");
    assert_eq!(model.groups.len(), 1);
    let g = &model.groups[0];
    assert_eq!(g.id, group);
    assert_eq!(g.name, "Titles");
    assert_eq!(g.members, all[1..3].to_vec(), "in stack order");
    // Four fresh Nulls each span the whole comp, so the combined bar does.
    assert_eq!((g.in_frame, g.out_frame), span(&model, 1));
    // A fresh layer is visible and unlocked, so the header's faces agree.
    assert!(g.visible && !g.locked);
    // The stack itself is untouched: grouping moves nothing.
    assert_eq!(
        model
            .layers
            .iter()
            .map(|e| e.layer.layer_id)
            .collect::<Vec<_>>(),
        all
    );
}

/// The group-effects crossing (docs/impl/group-effects.md §6): the header's
/// stack is listed on the read model, added to through the group road, and
/// every existing param command reaches it through the shared instance
/// lookup — the same pattern grown its third arm, so a member's own stack
/// and the header's cannot be confused.
#[test]
fn a_headers_effects_cross_and_edit_through_the_shared_lookup() {
    let (_project, comp, layers) = comp_with_four();
    let all = ids(&layers);
    let group = comp
        .group_layers(all[1..3].to_vec(), "Titles".into())
        .expect("a group");

    assert!(
        comp.get_model().expect("model").groups[0]
            .effects
            .is_empty(),
        "an undressed header lists nothing"
    );
    comp.add_group_effect(group, "blur".into())
        .expect("the group road adds");
    // A driver has no graph to land on, so the group road refuses it.
    assert!(comp.add_group_effect(group, "wiggle".into()).is_err());

    let model = comp.get_model().expect("model");
    assert_eq!(model.groups[0].effects.len(), 1);
    assert_eq!(model.groups[0].effects[0].name, "blur");
    assert!(
        model.layers.iter().all(|e| e.info.effects.is_empty()),
        "no member's own stack grew"
    );

    // The staged handles, and the shared lookup routing an ordinary
    // layer command to the header's list: bypass through a member's own
    // LayerReference lands on the group, not the member.
    let handles = comp.get_group_effects(group).expect("handles");
    assert_eq!(handles.len(), 1);
    layers[1]
        .set_effect_enabled(&handles[0], false)
        .expect("the shared lookup routes to the group");
    let model = comp.get_model().expect("model");
    assert!(!model.groups[0].effects[0].enabled);
    assert!(model.layers.iter().all(|e| e.info.effects.is_empty()));

    // And remove, the same way; an unknown group refuses calmly.
    layers[1]
        .remove_effect(&handles[0])
        .expect("removed from the header");
    assert!(comp.get_model().expect("model").groups[0]
        .effects
        .is_empty());
    assert!(comp.get_group_effects(Uuid::now_v7()).is_err());
}

#[test]
fn a_headers_effect_copies_saves_resets_and_takes_a_preset() {
    let (_project, comp, layers) = comp_with_four();
    let group = comp
        .group_layers(ids(&layers)[1..3].to_vec(), "Titles".into())
        .expect("a group");
    comp.set_group_pass_through(group, false)
        .expect("a picture of its own");
    comp.add_group_effect(group, "lens_flare".into())
        .expect("a flare");
    let member = &layers[1];
    let held = comp.get_group_effects(group).expect("handles");
    let id = held[0].id();
    let seeded = member.seeded_defaults(id).expect("where it starts");
    assert!(!seeded.is_empty(), "the group's own picture has a middle");
    for row in seeded {
        assert_eq!(held[0].get_value(row.id).expect("a value"), row.value);
    }

    member.add_effect("cloud".into()).expect("a cloud");
    let cloud = &member.get_effects().expect("handles")[0];
    let sun = (member.seeded_defaults(cloud.id()).expect("where it starts"))
        .into_iter()
        .find(|row| row.id == "sun_colour")
        .expect("a colour is put back too");
    assert_eq!(cloud.get_value(sun.id).expect("a value"), sun.value);
    member.remove_effect(cloud).expect("removed");

    member.copy_effects(vec![id]).expect("copied");
    let text = member.save_preset("Move".into(), Some(id)).expect("saved");
    member
        .load_preset(text, None, Some(0), Some(group))
        .expect("loaded");
    let model = comp.get_model().expect("model");
    assert_eq!(model.groups[0].effects.len(), 2);
    assert!(model.layers.iter().all(|e| e.info.effects.is_empty()));
}

/// A link that would cross the new comp's edge is kept by a hidden copy on
/// the near side, both ways, and the whole thing is one undo.
#[test]
fn precompose_keeps_split_links_with_hidden_copies() {
    use crate::api::layer::BridgeMatte;
    let (project, comp, layers) = comp_with_four();
    let all = ids(&layers);
    layers[1].set_parent(Some(all[0]), 0).expect("parented");
    layers[3]
        .set_matte(Some(BridgeMatte {
            layer: all[2],
            luma: false,
            inverted: false,
        }))
        .expect("matted");
    assert!(comp
        .precompose_splits_links(all[1..3].to_vec(), false)
        .expect("asked"));
    assert!(!comp
        .precompose_splits_links(vec![all[0]], true)
        .expect("asked"));

    let pre = comp
        .precompose(all[1..3].to_vec(), "Packed".into(), false, false, None)
        .expect("precomposed");
    let Some(crate::api::project_item::ItemReference::Composition(inner)) =
        pre.get_source_item().expect("source")
    else {
        panic!("a Precomp layer's source is a composition");
    };
    let inside = inner.get_model().expect("model").layers;
    assert_eq!(inside.len(), 3, "the parent was copied in");
    let parent = layers[1].layer_id;
    let moved = inside
        .iter()
        .find(|e| e.layer.layer_id == parent)
        .expect("moved");
    let copy = inside
        .iter()
        .find(|e| !e.info.switches.visible)
        .expect("copy");
    assert_eq!(
        moved.layer.get_parent().expect("parent"),
        Some(copy.layer.layer_id)
    );

    let outside = comp.get_model().expect("model").layers;
    assert_eq!(outside.len(), 4, "the matte was left behind as a copy");
    let left = outside
        .iter()
        .find(|e| !e.info.switches.visible)
        .expect("copy");
    let matte = layers[3].get_matte().expect("matte").expect("still matted");
    assert_eq!(matte.layer, left.layer.layer_id);

    project.undo().expect("undo");
    assert_eq!(comp.get_model().expect("model").layers.len(), 4);
    assert_eq!(
        layers[3].get_matte().expect("matte").expect("matted").layer,
        all[2]
    );
}

/// A duplicate is a comp of its own: fresh layer and effect ids, parent
/// and matte on its own layers, the original untouched, one undo.
#[test]
fn duplicating_a_comp_gives_its_layers_fresh_ids() {
    use crate::api::layer::BridgeMatte;
    let (project, comp, layers) = comp_with_four();
    let all = ids(&layers);
    layers[1].set_parent(Some(all[0]), 0).expect("parented");
    layers[3]
        .set_matte(Some(BridgeMatte {
            layer: all[2],
            luma: false,
            inverted: false,
        }))
        .expect("matted");
    layers[2].add_effect("blur".into()).expect("an effect");
    let before = comp.composition().expect("original");

    let copy = comp
        .duplicate(false)
        .expect("duplicated")
        .composition()
        .expect("copy");
    let every_id = |c: &lumit_core::model::Composition| -> Vec<Uuid> {
        c.layers
            .iter()
            .flat_map(|l| std::iter::once(l.id).chain(l.effects.iter().map(|e| e.id)))
            .collect()
    };
    let (old, new) = (every_id(&before), every_id(&copy));
    assert_eq!(new.len(), 5);
    assert!(new.iter().all(|id| !old.contains(id)), "no id is kept");
    assert_eq!(copy.layers[1].parent, Some(copy.layers[0].id));
    assert_eq!(
        copy.layers[3].matte.map(|m| m.layer),
        Some(copy.layers[2].id)
    );
    assert_eq!(*comp.composition().expect("original"), *before);

    project.undo().expect("undo");
    assert!(comp.document().expect("document").comp(copy.id).is_none());
}

#[test]
fn precomposing_a_group_keeps_the_headers_stack_and_restores_it_on_undo() {
    let (project, comp, layers) = comp_with_four();
    let all = ids(&layers);
    let group = comp
        .group_layers(all[1..3].to_vec(), "Titles".into())
        .expect("a group");
    comp.add_group_effect(group, "blur".into())
        .expect("dressed");

    let pre = comp
        .precompose(
            all[1..3].to_vec(),
            "Packed".into(),
            false,
            false,
            Some(BridgePrecomposeGroup {
                id: group,
                whole: true,
            }),
        )
        .expect("precomposed");
    let before = comp.composition().expect("converted parent");
    assert!(before.groups.is_empty());
    let packed = before
        .layers
        .iter()
        .find(|layer| layer.id == pre.layer_id)
        .expect("the Precomp layer");
    let lumit_core::model::LayerKind::Precomp { comp: inner } = packed.kind else {
        panic!("expected a Precomp");
    };
    let doc = comp.document().expect("converted document");
    let packed_group = &doc.comp(inner).expect("new comp").groups[0];
    assert_eq!(packed_group.id, group);
    assert_eq!(packed_group.effects.len(), 1);
    assert_eq!(packed_group.members, all[1..3]);

    // One undo puts the band back, wardrobe included, and the layers too.
    project.undo().expect("undo");
    let back = comp.get_model().expect("model");
    assert_eq!(back.groups.len(), 1);
    assert_eq!(back.groups[0].effects.len(), 1);
    assert_eq!(back.groups[0].members, all[1..3].to_vec());

    project.redo().expect("redo");
    assert_eq!(*comp.composition().expect("redone"), *before);

    // A dangling group id refuses before anything commits.
    assert!(comp
        .precompose(
            all[1..3].to_vec(),
            "Packed".into(),
            false,
            false,
            Some(BridgePrecomposeGroup {
                id: Uuid::now_v7(),
                whole: true,
            }),
        )
        .is_err());
}

/// One switch click on a multi-selection is **one** undo step (the owner's
/// 53-layer Ctrl+A recorded 53), and a locked sibling sits its share out
/// while the clicked row's own refusal is the whole call's.
#[test]
fn a_selection_switch_is_one_step_and_a_locked_sibling_sits_out() {
    let (project, comp, layers) = comp_with_four();
    let all = ids(&layers);
    layers[2]
        .set_switch(crate::api::layer::BridgeLayerSwitch::Locked, true)
        .expect("lock the sibling");

    comp.set_switch_on_layers(
        all[0],
        all[0..3].to_vec(),
        BridgeLayerSwitch::Visible,
        false,
    )
    .expect("the batch lands");
    let model = comp.get_model().expect("model");
    let visible = |m: &BridgeCompModel, i: usize| m.layers[i].info.switches.visible;
    assert!(!visible(&model, 0) && !visible(&model, 1));
    assert!(
        visible(&model, 2),
        "the locked sibling silently kept its state"
    );
    assert!(visible(&model, 3), "the unpicked layer was never targeted");

    // One undo restores every layer at once — the complaint this fixes.
    project.undo().expect("undo");
    let back = comp.get_model().expect("model");
    assert!(back.layers.iter().all(|e| e.info.switches.visible));

    // The clicked row is not exempted from its own refusal rules: a click
    // that lands *on* the locked row refuses whole, committing nothing.
    assert!(comp
        .set_switch_on_layers(
            all[2],
            all[0..3].to_vec(),
            BridgeLayerSwitch::Visible,
            false
        )
        .is_err());
    let held = comp.get_model().expect("model");
    assert!(
        held.layers.iter().all(|e| e.info.switches.visible),
        "a refused call commits nothing at all"
    );
}

#[test]
fn a_group_switch_passes_over_the_locked_layers_in_it() {
    let (project, comp, layers) = comp_with_four();
    let all = ids(&layers);
    let group = comp
        .group_layers(all[0..3].to_vec(), "Set".into())
        .expect("grouped");
    layers[1]
        .set_switch(BridgeLayerSwitch::Locked, true)
        .expect("lock one");

    comp.set_group_switch(group, BridgeGroupSwitch::Visible, false)
        .expect("the others turn off");
    let switches = |i: usize| {
        comp.get_model().expect("model").layers[i]
            .info
            .switches
            .clone()
    };
    assert!(!switches(0).visible && switches(1).visible && !switches(2).visible);
    project.undo().expect("undo");
    assert!(switches(0).visible && switches(2).visible);

    comp.set_group_switch(group, BridgeGroupSwitch::Locked, true)
        .expect("all locked");
    comp.set_group_switch(group, BridgeGroupSwitch::Visible, false)
        .expect("nothing left to turn off");
    assert!((0..3).all(|i| switches(i).visible && switches(i).locked));
    comp.set_group_switch(group, BridgeGroupSwitch::Locked, false)
        .expect("all unlocked");
    assert!((0..3).all(|i| !switches(i).locked));
}

/// Dragging one selected bar slides the whole selection as one step, and
/// the earliest bar hitting comp zero stops the set with its shape intact
/// — the same wall the group bar's drag has.
#[test]
fn a_selection_slide_moves_every_layer_as_one_step_and_clamps_as_a_unit() {
    let (project, comp, layers) = comp_with_four();
    let all = ids(&layers);
    let before = comp.get_model().expect("model");

    comp.slide_layers(vec![all[0], all[1], all[2]], 12, 0)
        .expect("the selection slides");
    let after = comp.get_model().expect("model");
    for i in 0..3 {
        assert_eq!(
            span(&after, i),
            (span(&before, i).0 + 12, span(&before, i).1 + 12),
            "layer {i} moved whole"
        );
    }
    assert_eq!(span(&after, 3), span(&before, 3), "the unpicked one held");

    project.undo().expect("undo");
    let back = comp.get_model().expect("model");
    for i in 0..4 {
        assert_eq!(span(&back, i), span(&before, i), "one undo took it all");
    }

    // Stagger two layers, then drive the pair at the wall: the earlier one
    // stops at zero and the later one keeps its distance from it.
    comp.slide_layers(vec![all[0]], 5, 0).expect("stagger one");
    comp.slide_layers(vec![all[2]], 12, 0)
        .expect("stagger the other");
    comp.slide_layers(vec![all[0], all[2]], -1000, 0)
        .expect("clamped, not refused");
    let walled = comp.get_model().expect("model");
    assert_eq!(span(&walled, 0).0, 0, "the earliest bar sits on the wall");
    assert_eq!(
        span(&walled, 2).0,
        7,
        "and the set kept its shape rather than folding against it"
    );
}

#[test]
fn a_layer_between_frames_slides_right_to_the_start() {
    let (_project, comp, layers) = comp_with_four();
    let at = |num: i64| lumit_core::time::Rational::new(num, 1000).unwrap();
    layers[0]
        .commit(lumit_core::ops::Op::SetLayerSpan {
            comp: comp.id(),
            layer: layers[0].id(),
            in_point: CompTime(at(173)),
            out_point: CompTime(at(2173)),
            start_offset: CompTime(at(173)),
        })
        .unwrap();
    comp.slide_layers(vec![layers[0].id()], -100, 0).unwrap();
    let moved = layers[0].item().unwrap();
    assert_eq!((moved.in_point.0, moved.out_point.0), (at(0), at(2000)));
}

/// Staggering places each layer a step after the one before it, from the
/// earliest in point, in one undo step; a step of 0 lines them up; and a
/// fan holds each layer at comp zero on its own.
#[test]
fn a_stagger_places_layers_in_order_and_a_fan_stops_each_at_the_wall() {
    let (project, comp, layers) = comp_with_four();
    let all = ids(&layers);
    comp.slide_layers(vec![all[1]], 10, 0)
        .expect("move one off zero");
    let before = comp.get_model().expect("model");

    comp.stagger_layers(vec![all[2], all[1], all[0]], 3)
        .expect("staggered");
    let after = comp.get_model().expect("model");
    assert_eq!(span(&after, 2).0, 0, "the first given starts earliest");
    assert_eq!(span(&after, 1).0, 3);
    assert_eq!(span(&after, 0).0, 6);
    assert_eq!(
        span(&after, 1).1 - span(&after, 1).0,
        span(&before, 1).1 - span(&before, 1).0,
        "a layer keeps its length"
    );
    project.undo().expect("undo");
    let back = comp.get_model().expect("model");
    for i in 0..4 {
        assert_eq!(span(&back, i), span(&before, i), "one undo took it all");
    }

    comp.stagger_layers(vec![all[1], all[3]], 0)
        .expect("aligned");
    let lined = comp.get_model().expect("model");
    assert_eq!(span(&lined, 1).0, span(&lined, 3).0, "both start together");

    comp.fan_layers(
        vec![all[0], all[1]],
        vec![
            comp.time_of_frame(-5).unwrap(),
            comp.time_of_frame(4).unwrap(),
        ],
    )
    .expect("clamped, not refused");
    let fanned = comp.get_model().expect("model");
    assert_eq!(span(&fanned, 0).0, 0, "already on the wall, it stays");
    assert_eq!(span(&fanned, 1).0, span(&lined, 1).0 + 4);
}

#[test]
fn a_layer_that_starts_before_the_composition_moves_only_as_far_as_asked() {
    let (_project, comp, layers) = comp_with_four();
    let all = ids(&layers);
    let at = |frame: i64| comp.time_of_frame(frame).expect("a time");
    let length = span(&comp.get_model().expect("model"), 0).1;
    layers[0]
        .set_span(BridgeSpan {
            in_point: at(-10),
            out_point: at(length - 10),
            start_offset: at(-10),
        })
        .expect("starts early");
    let ins = || {
        let model = comp.get_model().expect("model");
        (span(&model, 0).0, span(&model, 1).0)
    };
    assert_eq!(ins(), (-10, 0));

    comp.slide_layers(vec![all[0], all[1]], 3, 0)
        .expect("right");
    assert_eq!(ins(), (-7, 3));
    comp.slide_layers(vec![all[0], all[1]], -2, 0)
        .expect("held");
    assert_eq!(ins(), (-7, 3));
    comp.fan_layers(vec![all[0], all[1]], vec![at(0), at(2)])
        .expect("fanned");
    assert_eq!(ins(), (-7, 5));
}

#[test]
fn a_new_audio_layer_starts_on_the_audio_label() {
    let (_project, comp, _layers) = comp_with_four();
    comp.add_empty_audio_layer(Some(0)).expect("an audio layer");
    let model = comp.get_model().expect("the model");
    assert_eq!(model.layers[0].info.label, 1);
}

#[test]
fn spans_given_together_are_one_step_and_a_refused_one_changes_nothing() {
    let (project, comp, layers) = comp_with_four();
    let all = ids(&layers);
    let before = comp.get_model().expect("model");
    let to = |frame: i64| {
        let mut span = layers[0].get_span().expect("span");
        span.out_point = comp.time_of_frame(frame).expect("a time");
        span
    };

    comp.set_layer_spans(vec![all[0], all[2]], vec![to(12), to(30)])
        .expect("both are trimmed");
    let after = comp.get_model().expect("model");
    assert_eq!(span(&after, 0).1, 12);
    assert_eq!(span(&after, 2).1, 30);
    assert_eq!(span(&after, 1), span(&before, 1));

    project.undo().expect("undo");
    let back = comp.get_model().expect("model");
    for i in 0..4 {
        assert_eq!(span(&back, i), span(&before, i));
    }

    assert!(comp
        .set_layer_spans(vec![all[0], all[2]], vec![to(12), to(-1)])
        .is_err());
    assert_eq!(span(&comp.get_model().expect("model"), 0), span(&before, 0));
}
