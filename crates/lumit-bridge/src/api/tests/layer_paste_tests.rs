use super::*;
use crate::api::layer::{BridgeLayerSwitch, BridgeSpan};

#[test]
fn layers_pasted_together_keep_their_parent_and_their_spacing() {
    let (project, comp, _, _) = cut_row(1);
    let parent = comp.add_solid_layer(None).expect("a parent");
    let child = comp.add_solid_layer(None).expect("a child");
    child
        .set_parent(Some(parent.layer_id), 0)
        .expect("parented");
    let span = |num: i64| BridgeSpan {
        in_point: BridgeRational { num, den: 1 },
        out_point: BridgeRational {
            num: num + 1,
            den: 1,
        },
        start_offset: BridgeRational { num, den: 1 },
    };
    child.set_span(span(1)).expect("moved");
    parent.set_span(span(0)).expect("moved");
    let texts: Vec<String> = [&child, &parent]
        .map(|l| l.copy_layer().expect("copied"))
        .into();
    let elsewhere = comp.duplicate(false).expect("another composition");
    child.delete().expect("cut");
    parent.delete().expect("cut");
    let at = |seconds: i64| {
        let settings = comp.get_settings().expect("settings");
        seconds * i64::from(settings.fps_num) / i64::from(settings.fps_den)
    };

    for comp in [&comp, &elsewhere] {
        let before = comp.get_layers().expect("layers").len();
        let pasted = comp
            .edit_layers(
                vec![],
                crate::api::composition::layer_edit::BridgeLayerEdit::Paste {
                    documents: texts.clone(),
                    at_frame: Some(at(2)),
                },
                None,
            )
            .expect("pasted");
        assert_eq!(
            pasted[0].get_parent().expect("read"),
            Some(pasted[1].layer_id)
        );
        let starts = [&pasted[0], &pasted[1]].map(|l| l.get_span().expect("span").in_point.num);
        assert_eq!(starts, [3, 2]);
        assert_eq!(comp.get_layers().expect("layers")[..2], pasted[..]);
        project.undo().expect("undone");
        assert_eq!(comp.get_layers().expect("layers").len(), before);
    }
}

#[test]
fn a_locked_layer_is_duplicated_with_the_rest_of_the_selection() {
    use crate::api::composition::layer_edit::BridgeLayerEdit;
    let (project, comp, _, _) = cut_row(1);
    let open = comp.add_solid_layer(None).expect("a layer");
    let shut = comp.add_solid_layer(None).expect("a layer");
    shut.set_switch(BridgeLayerSwitch::Locked, true)
        .expect("locked");
    let before = comp.get_layers().expect("layers");
    let copies = comp
        .edit_layers(vec![open.id(), shut.id()], BridgeLayerEdit::Duplicate, None)
        .expect("duplicated");
    assert_eq!(copies.len(), 2);
    assert_eq!(comp.get_layers().expect("layers").len(), before.len() + 2);
    project.undo().expect("undone");
    assert_eq!(comp.get_layers().expect("layers"), before);
}

#[test]
fn a_locked_layer_in_the_selection_keeps_no_other_from_an_edit() {
    use crate::api::composition::layer_edit::BridgeLayerEdit;
    let (_, comp, _, _) = cut_row(1);
    let open = comp.add_solid_layer(None).expect("a layer");
    let shut = comp.add_solid_layer(None).expect("a layer");
    shut.set_switch(BridgeLayerSwitch::Locked, true)
        .expect("locked");
    let solo = |ids| {
        let action = BridgeLayerEdit::Switch {
            which: BridgeLayerSwitch::Solo,
            enabled: true,
        };
        comp.edit_layers(ids, action, None)
    };
    assert!(solo(vec![shut.id()]).is_err());
    solo(vec![open.id(), shut.id()]).expect("the open one is edited");
    let on = |l: &crate::api::layer::LayerReference| l.get_info().expect("info").switches.solo;
    assert!(on(&open) && !on(&shut));
}

#[test]
fn a_composition_is_not_pasted_or_swapped_into_itself() {
    use crate::api::project_item::ItemReference;
    let (project, inner, _, _) = cut_row(1);
    let outer = project
        .new_composition("Outer".into(), None)
        .expect("a composition");
    outer
        .cut_place_comp(None, &inner, 0)
        .expect("a Sequence layer");
    let text = outer.get_layers().expect("layers")[0]
        .copy_layer()
        .expect("copied");
    assert!(inner.paste_layer(text, None).is_err());
    assert_eq!(
        inner.cut_place_comp(None, &outer, 0).expect("answered"),
        crate::api::cut::BridgeCutResult::NestingLoop
    );
    let solid = inner.add_solid_layer(None).expect("a layer");
    assert!(!inner
        .replacement_sources(vec![solid.id()])
        .expect("asked")
        .iter()
        .any(|(item, _)| matches!(item, ItemReference::Composition(c) if c.id==outer.id)));
}

#[test]
fn a_look_saved_on_one_picture_size_fits_another() {
    use lumit_core::model::EffectValue;
    let (project, comp, row, _) = cut_row(1);
    let big = comp.add_solid_layer(None).expect("a layer");
    let mut settings = comp.get_settings().expect("settings");
    let (w, h) = (f64::from(settings.width), f64::from(settings.height));
    (settings.width, settings.height) = (settings.width / 4, settings.height / 4);
    let comp = project
        .new_composition("Small".into(), Some(settings))
        .expect("comp");
    let small = comp.add_adjustment_layer(None).expect("a layer");
    let at = |layer: &LayerReference, name: &str, rows: [&str; 2]| {
        let effects = layer.item().expect("read").effects;
        let fx = effects.iter().rfind(|e| e.effect.match_name == name);
        rows.map(|id| match fx.and_then(|e| e.param(id)) {
            Some(EffectValue::Float(p)) => p.value_at(0.0),
            _ => f64::NAN,
        })
    };

    let emitter = ["emitter_position_x", "emitter_position_y"];
    big.add_effect("particulate".into()).expect("added");
    let ids = vec![big.item().expect("read").effects[0].id];
    let text = big
        .save_preset_parts("Look".into(), ids, false, false)
        .expect("saved");
    small.add_effect("particulate".into()).expect("added");
    let head = small.item().expect("read").effects[0].id;
    small.add_systems(head, Some(text), 0).expect("added");
    assert_eq!(small.item().expect("read").effects.len(), 2);
    assert_eq!(at(&small, "particulate", emitter), [w / 8.0, h / 8.0]);

    let clip = row_clips(&row)[0].id;
    row.add_clip_effect(clip, "correction".into())
        .expect("added");
    let doc = row.document().expect("read");
    let text = crate::api::stills::grade_text(&doc, &row, Some(clip)).expect("kept");
    small.paste_effects(text, 0).expect("pasted");
    small.add_effect("correction".into()).expect("added");
    let window = ["win1_x", "win1_y"];
    let fresh = at(&small, "correction", window);
    let last = small.item().expect("read").effects.len() - 1;
    let fx = small.get_effects().expect("read").remove(last);
    small.remove_effect(&fx).expect("removed");
    assert_eq!(at(&small, "correction", window), fresh);
}

#[test]
fn layers_pasted_in_another_project_bring_what_they_show() {
    use crate::api::composition::layer_edit::BridgeLayerEdit;
    use lumit_core::model::{LayerKind, ProjectItem};
    let (from, inner, _, _) = cut_row(1);
    inner.add_solid_layer(None).expect("a solid");
    let outer = from.new_composition("Outer".into(), None).expect("comp");
    outer.cut_place_comp(None, &inner, 0).expect("placed");
    outer.add_solid_layer(None).expect("a solid");
    let ids: Vec<Uuid> = (outer.get_layers().expect("layers").iter())
        .map(|l| l.id())
        .collect();
    let text = outer.copy_layers(ids).expect("copied");
    from.close().expect("closed");

    let project = LumitBridgeState::new_project(None).expect("a new project");
    let comp = project.new_composition("Scene".into(), None).expect("comp");
    let paste = || {
        let documents = vec![text.clone()];
        let at_frame = None;
        comp.edit_layers(
            vec![],
            BridgeLayerEdit::Paste {
                documents,
                at_frame,
            },
            None,
        )
        .expect("pasted")
    };
    let items = || {
        let doc = comp.document().expect("read");
        let seen = |item: &&ProjectItem| !matches!(item, ProjectItem::Folder(_));
        doc.items.iter().filter(seen).count()
    };
    assert_eq!(paste().len(), 2);
    let brought = items();
    paste();
    assert_eq!(items(), brought, "nothing comes across twice");

    let doc = comp.document().expect("read");
    let mut footage = 0;
    for composition in doc.project_compositions() {
        for layer in &composition.layers {
            match &layer.kind {
                LayerKind::Solid { def } => assert!(doc.item(*def).is_some()),
                LayerKind::Sequence { clips } => {
                    for clip in clips.iter() {
                        let item = doc.item(clip.source.id()).expect("it is here");
                        footage += usize::from(matches!(item, ProjectItem::Footage(_)));
                    }
                }
                _ => {}
            }
        }
    }
    assert_eq!(footage, 1);
    project.undo().expect("undone");
    project.undo().expect("undone");
    assert_eq!(items(), 1, "one step each");
}
