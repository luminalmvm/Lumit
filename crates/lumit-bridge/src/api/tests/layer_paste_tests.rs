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
