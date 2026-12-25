use super::*;
use crate::api::layer::BridgeSpan;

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
