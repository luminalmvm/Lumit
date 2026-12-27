use super::*;

#[test]
fn template_placements_keep_words_timing_and_effects_through_independence_and_undo(
) -> Result<(), Box<dyn std::error::Error>> {
    use crate::api::template::{BridgeControlValue, BridgeRowKind, BridgeRowRef};
    let project = LumitBridgeState::new_project(None)?;
    let edit = project.new_composition("Edit".into(), None)?;
    let design = project.new_composition("Caption".into(), None)?;
    let mut settings = design.get_settings()?;
    settings.duration = design.time_of_frame(24)?;
    design.set_settings(settings, None)?;
    let text = design
        .create_artwork(
            BridgeArtwork::Title {
                name: "Title".into(),
            },
            None,
        )?
        .content;
    let ids = design.add_controls(vec![BridgeRowRef {
        kind: BridgeRowKind::Text,
        layer: text.id(),
        props: vec![],
        owner: None,
        param: None,
        param_y: None,
        label: "Text".into(),
    }])?;
    let add = |target, at, end| {
        edit.cut_insert_template(
            design.id(),
            BridgeArtworkSpan {
                target,
                start_frame: at,
                end_frame: Some(end),
            },
        )
    };
    let first = add(None, 12, 36)?;
    let next = add(Some(first.layer.id()), 36, 60)?;
    assert_eq!(first.layer.id(), next.layer.id());
    let under = row_clips(&first.layer);
    assert_eq!(under[0].source, under[1].source);
    let overlay = add_artwork(
        &edit,
        BridgeArtwork::Rectangle { name: "Box".into() },
        Some(first.layer.id()),
        25,
        50,
    )?;
    assert_ne!(overlay.layer.id(), first.layer.id());
    assert_eq!(edit.get_layers().expect("layers")[0], overlay.layer);
    assert_eq!(row_clips(&first.layer), under);
    let row = &first.layer;
    let words = |id| row.get_copy(Some(id)).expect("values").expect("copy").title;
    row.set_copy_value(
        ids.first().ok_or("text control")?.clone(),
        BridgeControlValue::Text("Second".into()),
        Some(next.clip),
    )
    .expect("words");
    assert_eq!(words(first.clip).as_deref(), Some("Title"));
    assert_eq!(words(next.clip).as_deref(), Some("Second"));
    let before = row_clips(row);
    assert_eq!(
        edit.edit_selection(
            crate::api::cut::selection::BridgeSelectionEdit::MakeIndependent { clip: next.clip },
            None
        )?
        .result,
        BridgeCutResult::Done
    );
    assert_ne!(row_clips(row)[0].source, row_clips(row)[1].source);
    assert_eq!(words(next.clip).as_deref(), Some("Second"));
    project.undo().expect("undo");
    assert_eq!(row_clips(row), before);
    let graph = edit
        .cut_add_node_graph(next.clip, "Glow".into())
        .expect("add")
        .expect("graph");
    let clips = row_clips(row);
    assert!(clips[0].effects.is_empty());
    assert_eq!(
        lumit_core::fx::effects::node_graph::comp_of(&clips[1].effects[0]),
        Some(graph.id())
    );
    assert_eq!(row_frames(row), [(12, 36), (36, 60)]);
    project.undo().expect("undo");
    assert_eq!(row_clips(row), before);
    assert!(graph.get_settings().is_err());
    let child = before[0].source.id();
    let source = CompositionReference::new(edit.project_id(), child);
    assert_eq!(
        edit.cut_nested_frame(row.id(), next.clip, 41)
            .expect("source time"),
        5
    );
    assert_eq!(
        edit.cut_nested_frame(row.id(), next.clip, 24)
            .expect("first frame"),
        0
    );
    let wrapper = source
        .cut_timeline_from_source("Programme".into())
        .expect("wrapper");
    let placed = row_clips(&wrapper.get_layers().expect("layers")[0]);
    assert_eq!(placed.len(), 1);
    assert_eq!(placed[0].source.id(), child);
    project.undo().expect("undo wrapper");
    assert!(wrapper.get_settings().is_err());
    assert_eq!(words(next.clip).as_deref(), Some("Second"));
    Ok(())
}

#[test]
fn folding_keeps_internal_mattes_and_parents_and_refuses_to_sever_external_ones(
) -> Result<(), Box<dyn std::error::Error>> {
    use crate::api::cut::fold::BridgeFoldIssue;
    use crate::api::layer::BridgeMatte;
    let project = LumitBridgeState::new_project(None).expect("project");
    let edit = project
        .new_composition("Edit".into(), None)
        .expect("timeline");
    let lower = add_artwork(
        &edit,
        BridgeArtwork::Rectangle { name: "Box".into() },
        None,
        12,
        40,
    )?;
    let upper = add_artwork(
        &edit,
        BridgeArtwork::Title {
            name: "Words".into(),
        },
        Some(lower.layer.id()),
        12,
        40,
    )?;
    let empty = edit.add_sequence_layer(None).expect("empty layer");
    upper
        .layer
        .set_parent(Some(lower.layer.id()), 12)
        .expect("parent");
    upper
        .layer
        .set_matte(Some(BridgeMatte {
            layer: lower.layer.id(),
            luma: false,
            inverted: true,
        }))
        .expect("matte");
    let before = row_clips(&upper.layer);
    let external = edit
        .cut_fold_selection(vec![upper.clip], false, "Caption".into())
        .expect("answer")
        .composition
        .expect("nested with parent links");
    assert_eq!(
        upper.layer.get_parent().expect("live parent"),
        Some(lower.layer.id())
    );
    assert_eq!(
        upper
            .layer
            .get_matte()
            .expect("live matte")
            .expect("present")
            .layer,
        lower.layer.id()
    );
    let inner = external.get_layers().expect("inner")[0].clone();
    assert_eq!(inner.get_parent().expect("applied in parent"), None);
    assert_eq!(inner.get_matte().expect("applied in parent"), None);
    let occurrence = upper.layer.get_clips()?[0].id;
    let clip = inner.get_clips()?[0].id;
    let raised = LayerReference::new(edit.project_id(), edit.id(), inner.id());
    let lift = edit.cut_move_across_composition(occurrence, vec![clip], None, false, false, 3)?;
    assert_eq!(lift.issue, None);
    assert_eq!(raised.get_parent()?, Some(lower.layer.id()));
    assert_eq!(
        raised.get_matte()?.ok_or("lost matte")?.layer,
        lower.layer.id()
    );
    let back = edit.cut_move_across_composition(occurrence, vec![clip], None, true, false, 15)?;
    assert_eq!(back.issue, None);
    assert_eq!(inner.get_matte()?, None);
    assert_eq!(inner.get_parent()?, None);
    project.undo()?;
    project.undo()?;
    project.undo().expect("undo");
    let copied = edit
        .cut_duplicate(
            vec![upper.clip],
            upper.clip,
            50,
            None,
            false,
            BridgeCutMove {
                overlap: false,
                ripple: false,
                nudge_ticks: 0,
                transition: None,
            },
        )
        .expect("duplicate");
    assert_eq!(copied, BridgeCutResult::Done);
    let refused = edit
        .cut_fold_selection(vec![upper.clip], false, "Partial".into())
        .expect("answer");
    assert_eq!(refused.issue, Some(BridgeFoldIssue::LayerLink));
    assert!(refused.composition.is_none());
    project.undo().expect("remove later title");
    assert_eq!(row_clips(&upper.layer), before);
    let made = edit
        .cut_fold_selection(vec![upper.clip, lower.clip], false, "Card".into())
        .expect("answer")
        .composition
        .expect("nested");
    let rows = made.get_layers().expect("inner layers");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].get_parent().expect("parent"), Some(rows[1].id()));
    assert_eq!(
        rows[0].get_matte().expect("matte").expect("present").layer,
        rows[1].id()
    );
    assert!(edit.get_layers().expect("outer layers").contains(&empty));
    project.undo().expect("undo");
    assert_eq!(row_clips(&upper.layer), before);
    assert_eq!(
        upper.layer.get_parent().expect("original parent"),
        Some(lower.layer.id())
    );
    Ok(())
}

#[test]
fn moving_an_overlay_into_a_shot_and_back_preserves_its_clock_words_and_undo(
) -> Result<(), Box<dyn std::error::Error>> {
    use crate::api::cut::fold::BridgeFoldIssue;
    let project = LumitBridgeState::new_project(None).expect("project");
    let shot = project.new_composition("Shot".into(), None).expect("shot");
    use crate::api::effect::{BridgeColour, BridgeScalar};
    use crate::api::shape::BridgeShapeEntryKind;
    let background = shot.create_artwork(
        BridgeArtwork::Rectangle { name: "Box".into() },
        Some(BridgeArtworkSpan {
            target: None,
            start_frame: 0,
            end_frame: Some(100),
        }),
    )?;
    let mut contents = background.content.get_shape_contents()?;
    let BridgeShapeEntryKind::Item(item) =
        &mut contents.first_mut().ok_or("missing rectangle")?.kind
    else {
        return Err("not a rectangle".into());
    };
    item.fill = Some(BridgeColour {
        r: BridgeScalar::Static(0.1),
        g: BridgeScalar::Static(0.02),
        b: BridgeScalar::Static(0.6),
        a: BridgeScalar::Static(1.0),
    });
    background.content.set_shape_contents(contents, None)?;
    let edit = shot
        .cut_timeline_from_source("Edit".into())
        .expect("timeline");
    let row = edit.get_layers().expect("layers").remove(0);
    let occurrence = row_clips(&row)[0].id;
    let offset = edit.time_of_frame(12).expect("offset");
    let end = edit.time_of_frame(400).expect("end");
    row.set_span(crate::api::layer::BridgeSpan {
        in_point: offset,
        start_offset: offset,
        out_point: end,
    })
    .expect("offset placement");
    let title = add_artwork(
        &edit,
        BridgeArtwork::Title {
            name: "Words".into(),
        },
        None,
        30,
        60,
    )?;
    title
        .layer
        .set_clip_fade(
            title.clip,
            Some(crate::api::layer::BridgeClipFade {
                seconds: 0.25,
                shape: crate::api::layer::BridgeClipFadeShape::Linear,
            }),
            None,
        )
        .expect("fade");
    row.set_switch(crate::api::layer::BridgeLayerSwitch::Audible, false)
        .expect("silent graphics layer");
    let fade = |seconds| crate::api::layer::BridgeClipFade {
        seconds,
        shape: crate::api::layer::BridgeClipFadeShape::Linear,
    };
    row.set_clip_fade(occurrence, Some(fade(2.0)), Some(fade(0.25)))
        .expect("fade at each edge");
    let crossed = edit
        .cut_move_across_composition(occurrence, vec![title.clip], None, true, true, 44)
        .expect("check overlapping fade");
    assert_eq!(crossed.issue, Some(BridgeFoldIssue::PlacementEffects));
    row.set_clip_fade(occurrence, Some(fade(0.0)), None)
        .expect("leave the later fade");
    let mut renderer = lumit_render::headless::HeadlessRenderer::new().ok();
    let mut pixels = || {
        renderer.as_mut().map(|r| {
            r.render_rgba(&edit.document().expect("document"), edit.id(), 32, 0.25)
                .expect("programme frame")
                .0
        })
    };
    let before = pixels();
    let clips = row_clips(&title.layer);
    let opened = edit
        .cut_move_across_composition(occurrence, vec![title.clip], None, true, true, 44)
        .expect("move in");
    assert_eq!(opened.issue, None);
    assert_eq!(opened.frame, Some(32));
    if let Some(original) = &before {
        let nested = pixels().ok_or("missing nested frame")?;
        assert_eq!(original.len(), nested.len());
        for (a, b) in original.chunks_exact(4).zip(nested.chunks_exact(4)) {
            assert_eq!(a[3], b[3]);
            assert!(a[..3].iter().zip(b).all(|(x, y)| x.abs_diff(*y) <= 1));
        }
    }
    assert_eq!(opened.composition.as_ref(), Some(&shot));
    let inside = shot.get_layers().expect("layers").remove(0);
    assert_eq!(inside.id(), title.layer.id());
    assert_eq!(row_clips(&inside), clips);
    assert_eq!(row_frames(&inside), [(18, 48)]);
    assert_eq!(
        shot.artwork_layer(inside.id(), title.clip)?
            .ok_or("missing artwork")?
            .get_text()?
            .ok_or("missing words")?
            .text,
        "Words"
    );
    let folder = tempfile::tempdir().expect("project folder");
    let path = folder.path().join("programme.lum");
    let saved = project
        .save(path.to_string_lossy().into_owned())
        .expect("save nested edit");
    let (reopened, _) = lumit_project::open(std::path::Path::new(&saved)).expect("reopen edit");
    let saved_shot = reopened.comp(shot.id()).expect("original composition id");
    let saved_row = saved_shot
        .layers
        .iter()
        .find(|l| l.id == inside.id())
        .expect("original layer id");
    assert_eq!(saved_row.kind, inside.item().expect("row").kind);
    assert_eq!(
        saved_row.start_offset,
        inside.item().expect("row").start_offset
    );
    let lifted = edit
        .cut_move_across_composition(occurrence, vec![title.clip], None, false, true, 32)
        .expect("move out");
    assert_eq!(lifted.issue, None);
    assert_eq!(lifted.frame, Some(44));
    assert!(
        pixels() == before,
        "the programme frame changed on returning to the parent"
    );
    assert_eq!(row_frames(&title.layer), [(30, 60)]);
    assert_eq!(row_clips(&title.layer), clips);
    project.undo().expect("undo lift");
    assert_eq!(row_frames(&inside), [(18, 48)]);
    project.undo().expect("undo move");
    assert_eq!(row_frames(&title.layer), [(30, 60)]);
    let _other = shot
        .cut_timeline_from_source("Another edit".into())
        .expect("second use");
    let refused = edit
        .cut_move_across_composition(occurrence, vec![title.clip], None, true, false, 44)
        .expect("refused");
    assert_eq!(refused.issue, Some(BridgeFoldIssue::SharedSource));
    assert_eq!(row_clips(&title.layer), clips);
    Ok(())
}
