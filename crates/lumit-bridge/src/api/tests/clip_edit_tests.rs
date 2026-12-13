//! The Cut edits that move clips somewhere new: nothing is lost on the way, and
//! one undo brings all of it back.

use super::*;
use crate::api::cut::{BridgeCutMove, BridgeCutResult};

/// Clips folded into a composition land there in the places they had, one clip
/// plays it across their span, and one undo puts the row back as it was.
#[test]
fn folded_clips_keep_their_places_and_come_back_whole() {
    let (project, comp, top, length) = cut_row(3);
    let before = row_frames(&top);
    let ids: Vec<Uuid> = row_clips(&top).iter().map(|c| c.id).collect();

    let made = comp
        .cut_clips_to_composition(vec![ids[1], ids[2]], false, "Folded".into())
        .expect("answered")
        .expect("made");

    assert_eq!(
        row_frames(&top),
        [(0, length), (length, 3 * length)],
        "one clip stands where the two did"
    );
    let inner = made.get_layers().expect("layers");
    assert_eq!(inner.len(), 1, "one row came across");
    assert_eq!(
        row_frames(&inner[0]),
        [(0, length), (length, 2 * length)],
        "they start from the composition's start"
    );
    assert_eq!(
        made.get_settings().expect("settings").duration,
        BridgeRational { num: 4, den: 1 },
        "as long as their span"
    );

    project.undo().expect("undone");
    assert_eq!(row_frames(&top), before);
}

#[test]
#[cfg(feature = "media")]
fn folding_keeps_a_shared_post_fader_send_on_a_dedicated_parent_layer() {
    use crate::api::cut::fold::BridgeFoldIssue;
    use crate::api::effect::BridgeScalar;
    use crate::api::layer::BridgeLayerKind;
    use crate::api::routes::BridgeSend;
    let dir = tempfile::tempdir().expect("temp dir");
    let Some((project, comp, footage)) = two_stream_recording(dir.path()) else {
        return;
    };
    let span = |num| BridgeRational { num, den: 1 };
    let mut target = None;
    for frame in [0, 60, 120] {
        assert_eq!(
            comp.cut_place(target, &footage, span(0), span(1), frame, false, true, None)
                .expect("placed"),
            BridgeCutResult::Done
        );
        target = comp.get_layers().expect("layers").first().copied();
    }
    let rows = comp.get_layers().expect("layers");
    let (row, sound) = (rows[0], rows[1]);
    let clips = row_clips(&row);
    let bus = comp.add_bus_layer(None).expect("bus");
    let send = |pre| BridgeSend {
        bus: bus.id(),
        level: BridgeScalar::Static(-6.0),
        pre,
        muted: false,
    };
    sound
        .set_audio_routes(None, vec![send(false)])
        .expect("route");
    let chosen = vec![clips[1].id, clips[2].id];
    let child = comp
        .cut_fold_selection(chosen.clone(), true, "Montage".into())
        .expect("answer")
        .composition
        .expect("montage");
    let rows = comp.get_layers().expect("outer layers");
    let picture_wrapper = rows
        .iter()
        .find(|r| r.id() != row.id() && r.get_kind().expect("kind") == BridgeLayerKind::Sequence)
        .expect("picture placement");
    let sound_wrapper = rows
        .iter()
        .find(|r| r.id() != sound.id() && r.get_kind().expect("kind") == BridgeLayerKind::Audio)
        .expect("sound placement");
    assert!(!row_clips(picture_wrapper)[0].audible && row_clips(sound_wrapper)[0].audible);
    assert_eq!(
        row_clips(picture_wrapper)[0].link,
        row_clips(sound_wrapper)[0].link
    );
    assert_eq!(
        sound_wrapper.item().expect("wrapper").audio_routes,
        sound.item().expect("original row").audio_routes
    );
    assert!(child.get_layers().expect("inner")[0]
        .item()
        .expect("row")
        .audio_routes
        .is_master());
    assert_eq!(row_clips(&row), vec![clips[0].clone()]);
    project.undo().expect("undo");
    assert_eq!(row_clips(&row), clips);
    sound
        .set_audio_routes(None, vec![send(true)])
        .expect("pre-fader");
    let result = comp
        .cut_fold_selection(chosen, true, "Montage".into())
        .expect("answer");
    assert_eq!(result.issue, Some(BridgeFoldIssue::SoundRouting));
    assert_eq!(row_clips(&row), clips);
}

/// A freeze cuts the clip at the playhead, holds that frame between the halves,
/// and moves what follows later by the hold, with no source lost either side.
#[test]
fn a_freeze_goes_between_two_halves_and_moves_what_follows() {
    let (project, comp, top, length) = cut_row(2);
    let before = row_frames(&top);
    let ids: Vec<Uuid> = row_clips(&top).iter().map(|c| c.id).collect();
    let (at, hold) = (length / 2, length / 4);
    let whole = row_clips(&top)[0].clone();

    let done = comp.cut_freeze(ids[0], at, hold, true);
    assert_eq!(done.expect("answered"), BridgeCutResult::Done);

    assert_eq!(
        row_frames(&top),
        [
            (0, at),
            (at, at + hold),
            (at + hold, length + hold),
            (length + hold, 2 * length + hold),
        ]
    );
    let clips = row_clips(&top);
    let moment = clips[0].source_out;
    assert_eq!(clips[0].source_in, whole.source_in);
    assert_eq!(clips[2].source_in, moment, "the next half picks up there");
    assert_eq!(clips[2].source_out, whole.source_out);
    assert_eq!(
        (clips[1].source_in, clips[1].source_out),
        (moment, moment),
        "the hold shows that one moment"
    );
    assert_eq!(clips[1].constant_speed(), Some(0.0), "and its line is at 0");

    project.undo().expect("undone");
    assert_eq!(row_frames(&top), before);
}

/// An overlap a drag makes under Auto crossfade takes the kind asked for, and
/// the kind goes when the overlap does, so a later one can't pick it back up.
#[test]
fn an_overlap_takes_the_kind_it_arrives_with_and_loses_it_when_it_goes() {
    let (_project, comp, top, length) = cut_row(2);
    let ids: Vec<Uuid> = row_clips(&top).iter().map(|c| c.id).collect();
    let how = BridgeCutMove {
        overlap: true,
        ripple: false,
        nudge_ticks: 0,
        transition: Some("iris_wipe".into()),
    };
    let moved = comp.cut_move(
        vec![ids[1]],
        ids[1],
        -(length / 4),
        None,
        false,
        how.clone(),
    );
    assert_eq!(moved.expect("answered"), BridgeCutResult::Done);
    let kind = row_clips(&top)[1].transition.clone();
    assert_eq!(kind.expect("a kind").effect.match_name, "iris_wipe");

    let moved = comp.cut_move(vec![ids[1]], ids[1], length / 4, None, false, how);
    assert_eq!(moved.expect("answered"), BridgeCutResult::Done);
    assert_eq!(row_clips(&top)[1].transition, None);
}

/// Asked for the kind it already is, an overlap keeps the rows it was given, and
/// taking the overlap off takes the kind with it.
#[test]
fn a_kind_keeps_its_rows_and_goes_with_its_overlap() {
    let (_project, comp, top, _) = cut_row(2);
    let ids: Vec<Uuid> = row_clips(&top).iter().map(|c| c.id).collect();
    let set = |kind: Option<&str>| {
        comp.cut_set_transition(ids[0], true, 12, kind.map(str::to_string), None, false)
            .expect("answered")
    };
    assert_eq!(set(Some("linear_wipe")), BridgeCutResult::Done);
    let first = row_clips(&top)[1].transition.clone().expect("a kind");
    assert_eq!(set(Some("linear_wipe")), BridgeCutResult::Done);
    assert_eq!(
        row_clips(&top)[1].transition.as_ref().map(|t| t.id),
        Some(first.id)
    );
    assert_eq!(set(Some("not_a_kind")), BridgeCutResult::Limit);

    assert_eq!(set(None), BridgeCutResult::Done);
    assert_eq!(row_clips(&top)[1].transition, None, "a dissolve again");
    assert_eq!(set(Some("radial_wipe")), BridgeCutResult::Done);
    let off = comp.cut_transition(ids[0], true, 0, false);
    assert_eq!(off.expect("answered"), BridgeCutResult::Done);
    assert_eq!(row_clips(&top)[1].transition, None, "gone with the overlap");
}

/// A dissolve's linked sound with nothing across fades over exactly the
/// pictures' overlap, and taking the dissolve off brings its edge back.
#[test]
fn a_linked_sound_fades_across_the_pictures_overlap() {
    use lumit_core::sequence::ClipSource;
    let (project, comp, top, length) = cut_row(2);
    let footage = FootageReference {
        project: project.id,
        id: match row_clips(&top)[0].source {
            ClipSource::Footage(id) => id,
            other => panic!("a footage clip, not {other:?}"),
        },
    };
    comp.add_audio_layer(&footage, None).expect("placed");
    let below = comp.get_layers().expect("layers").remove(0);
    below.convert_to_sequenced().expect("a row of clips");
    let sound = row_clips(&below)[0].id;
    let done = comp.cut_trim(sound, 0, length, false, false, false, None);
    assert_eq!(done.expect("trimmed"), BridgeCutResult::Done);
    let link = Uuid::now_v7();
    for row in [top, below] {
        let mut clips = row_clips(&row);
        clips[0].link = Some(link);
        row.commit(Op::SetSequenceClips {
            comp: comp.id(),
            layer: row.id(),
            clips,
        })
        .expect("linked");
    }
    let picture = row_clips(&top)[0].id;

    let done = comp.cut_transition(picture, true, 12, true);
    assert_eq!(done.expect("made"), BridgeCutResult::Done);
    assert_eq!(
        row_frames(&top),
        [(0, length + 6), (length - 6, 2 * length)]
    );
    let (seen, heard) = (row_clips(&top), row_clips(&below).remove(0));
    assert_eq!(
        heard.place_end(),
        seen[0].place_end(),
        "it ends with the picture"
    );
    let overlap = seen[0].place_end().checked_sub(seen[1].place_start);
    assert_eq!(Ok(heard.fade_out.seconds), overlap, "and fades across it");

    let done = comp.cut_transition(picture, true, 0, true);
    assert_eq!(done.expect("taken off"), BridgeCutResult::Done);
    assert_eq!(row_frames(&below), [(0, length)]);
    let heard = row_clips(&below).remove(0);
    assert_eq!(heard.fade_out.seconds, lumit_core::time::Rational::ZERO);
}

#[test]
fn graphic_placements_keep_words_timing_and_effects_through_independence_and_undo() {
    use crate::api::cut::place::graphics::BridgeGraphic;
    use crate::api::template::BridgeControlValue;
    let project = LumitBridgeState::new_project(None).expect("project");
    let edit = project
        .new_composition("Edit".into(), None)
        .expect("timeline");
    let add = |kind, target, at, end| {
        edit.cut_insert_graphic(kind, "Title".into(), target, at, Some(end), None)
            .expect("graphic")
    };
    let first = add(BridgeGraphic::Title, None, 12, 36);
    let next = add(BridgeGraphic::Title, Some(first.layer.id()), 36, 60);
    assert_eq!(first.layer.id(), next.layer.id());
    let under = row_clips(&first.layer);
    assert_eq!(under[0].source, under[1].source);
    let overlay = add(BridgeGraphic::Rectangle, Some(first.layer.id()), 25, 50);
    assert_ne!(overlay.layer.id(), first.layer.id());
    assert_eq!(edit.get_layers().expect("layers")[0], overlay.layer);
    assert_eq!(row_clips(&first.layer), under);
    let row = &first.layer;
    let words = |id| row.get_copy(Some(id)).expect("values").expect("copy").title;
    row.set_copy_value(
        "text".into(),
        BridgeControlValue::Text("Second".into()),
        Some(next.clip),
    )
    .expect("words");
    assert_eq!(words(first.clip).as_deref(), Some("Title"));
    assert_eq!(words(next.clip).as_deref(), Some("Second"));
    let before = row_clips(row);
    assert_eq!(
        edit.cut_make_independent(next.clip).expect("independent"),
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
}

#[test]
fn folding_keeps_internal_mattes_and_parents_and_refuses_to_sever_external_ones() {
    use crate::api::cut::{fold::BridgeFoldIssue, place::graphics::BridgeGraphic};
    use crate::api::layer::BridgeMatte;
    let project = LumitBridgeState::new_project(None).expect("project");
    let edit = project
        .new_composition("Edit".into(), None)
        .expect("timeline");
    let lower = edit
        .cut_insert_graphic(
            BridgeGraphic::Rectangle,
            "Box".into(),
            None,
            12,
            Some(40),
            None,
        )
        .expect("box");
    let upper = edit
        .cut_insert_graphic(
            BridgeGraphic::Title,
            "Words".into(),
            Some(lower.layer.id()),
            12,
            Some(40),
            None,
        )
        .expect("title");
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
    let inner = external.get_layers().expect("inner")[0];
    assert_eq!(inner.get_parent().expect("applied in parent"), None);
    assert_eq!(inner.get_matte().expect("applied in parent"), None);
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
}

#[test]
fn moving_an_overlay_into_a_shot_and_back_preserves_its_clock_words_and_undo() {
    use crate::api::cut::{fold::BridgeFoldIssue, place::graphics::BridgeGraphic};
    let project = LumitBridgeState::new_project(None).expect("project");
    let shot = project.new_composition("Shot".into(), None).expect("shot");
    let background = shot
        .cut_insert_graphic(
            BridgeGraphic::Rectangle,
            "Box".into(),
            None,
            0,
            Some(100),
            None,
        )
        .expect("rectangle");
    background
        .layer
        .set_copy_value(
            "fill".into(),
            crate::api::template::BridgeControlValue::Colour(vec![0.1, 0.02, 0.6, 1.0]),
            Some(background.clip),
        )
        .expect("fill");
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
    let title = edit
        .cut_insert_graphic(
            BridgeGraphic::Title,
            "Words".into(),
            None,
            30,
            Some(60),
            None,
        )
        .expect("overlay");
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
        .cut_move_across_composition(occurrence, vec![title.clip], true, true, 44)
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
        .cut_move_across_composition(occurrence, vec![title.clip], true, true, 44)
        .expect("move in");
    assert_eq!(opened.issue, None);
    assert_eq!(opened.frame, Some(32));
    assert!(
        pixels() == before,
        "the programme frame changed on entering the shot"
    );
    assert_eq!(opened.composition.as_ref(), Some(&shot));
    let inside = shot.get_layers().expect("layers").remove(0);
    assert_eq!(inside.id(), title.layer.id());
    assert_eq!(row_clips(&inside), clips);
    assert_eq!(row_frames(&inside), [(18, 48)]);
    assert_eq!(
        inside
            .get_copy(Some(title.clip))
            .expect("values")
            .expect("copy")
            .title
            .as_deref(),
        Some("Words")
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
        .cut_move_across_composition(occurrence, vec![title.clip], false, true, 32)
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
        .cut_move_across_composition(occurrence, vec![title.clip], true, false, 44)
        .expect("refused");
    assert_eq!(refused.issue, Some(BridgeFoldIssue::SharedSource));
    assert_eq!(row_clips(&title.layer), clips);
}

#[test]
#[cfg(feature = "media")]
fn independent_nested_sound_follows_only_its_picture_through_a_split(
) -> Result<(), Box<dyn std::error::Error>> {
    use crate::api::cut::place::graphics::native::{BridgeArtwork, BridgeArtworkSpan};
    use crate::api::layer::BridgeLayerSwitch;

    let dir = tempfile::tempdir()?;
    let path = dir.path().join("cue.wav");
    std::fs::write(&path, click_wav())?;
    let project = LumitBridgeState::new_project(None)?;
    let source = project.new_composition("Bumper".into(), None)?;
    let dialogue = project.import_footage(path.to_string_lossy().into_owned())?;
    source.add_audio_layer(&dialogue, None)?;
    source.create_artwork(
        BridgeArtwork::Title {
            name: "Original".into(),
        },
        None,
    )?;
    let edit = project.new_composition("Programme".into(), None)?;
    assert_eq!(
        edit.cut_place_comp(None, &source, 0)?,
        BridgeCutResult::Done
    );
    assert_eq!(source.composition_use_count()?, 1);
    let rows = edit.get_layers()?;
    assert_eq!(rows.len(), 2);
    let (picture, sound) = (rows[0], rows[1]);
    let first = row_clips(&picture)[0].id;
    let title = edit
        .create_artwork(
            BridgeArtwork::Title {
                name: "Overlay".into(),
            },
            Some(BridgeArtworkSpan {
                target: None,
                start_frame: 2,
                end_frame: Some(12),
            }),
        )?
        .clip
        .ok_or("no title")?;
    let moved = edit.cut_move_across_composition(first, vec![title], true, true, 5)?;
    assert_eq!(moved.result, BridgeCutResult::Done, "{:?}", moved.issue);
    project.undo()?;
    assert_eq!(
        edit.cut_razor(vec![picture], 20, true)?,
        BridgeCutResult::Done
    );
    assert_eq!(source.composition_use_count()?, 2);
    let before = (row_clips(&picture), row_clips(&sound));
    let right = before.0[1].id;
    use crate::api::cut::selection::BridgeSelectionEdit;
    let speed = || BridgeSelectionEdit::Speed {
        clips: vec![right, before.1[1].id],
        percent: 200.0,
        keep_direction: true,
    };
    let revision = edit.document_revision()?;
    sound.set_switch(BridgeLayerSwitch::Locked, true)?;
    assert_eq!(
        edit.edit_selection(speed(), Some(revision))?,
        BridgeCutResult::Stale
    );
    assert_eq!(edit.edit_selection(speed(), None)?, BridgeCutResult::Locked);
    assert_eq!(
        edit.edit_selection(
            BridgeSelectionEdit::Group {
                clips: vec![right, before.1[1].id],
                join: true
            },
            None
        )?,
        BridgeCutResult::Locked
    );
    assert_eq!(edit.cut_make_independent(right)?, BridgeCutResult::Locked);
    assert_eq!(before, (row_clips(&picture), row_clips(&sound)));
    sound.set_switch(BridgeLayerSwitch::Locked, false)?;
    let revision = edit.document_revision()?;
    assert_eq!(
        edit.edit_selection(speed(), Some(revision))?,
        BridgeCutResult::Done
    );
    let delta = edit.read_timeline(Some(revision))?;
    assert_eq!(delta.revision, revision + 1);
    let full = edit.get_model()?;
    let changes = delta.changes.ok_or("expected incremental clip read")?;
    assert_eq!(changes.len(), 2);
    for (change, entry) in changes.iter().zip(delta.model.layers) {
        assert_eq!((change.start, change.removed, change.total), (1, 1, 2));
        let changed = &entry.info.clips;
        assert_eq!(changed.len(), 1);
        assert!((changed[0].speed_percent.ok_or("clip speed")? - 200.).abs() < 1e-8);
        assert_eq!(changed[0], full.layers[change.index as usize].info.clips[1]);
    }
    project.undo()?;
    assert_eq!(before, (row_clips(&picture), row_clips(&sound)));
    assert_eq!(
        edit.read_timeline(Some(delta.revision))?
            .changes
            .ok_or("undo read")?
            .len(),
        2
    );
    assert!(edit.read_timeline(Some(revision))?.changes.is_none());
    assert_eq!(edit.cut_make_independent(right)?, BridgeCutResult::Done);
    let after = (row_clips(&picture), row_clips(&sound));
    assert_eq!(after.0[0], before.0[0]);
    assert_eq!(after.1[0], before.1[0]);
    assert_ne!(after.0[1].source, before.0[1].source);
    assert_eq!(after.0[1].source, after.1[1].source);
    assert_eq!(after.0[1].link, after.1[1].link);
    assert_eq!(source.composition_use_count()?, 1);
    project.undo()?;
    assert_eq!(before, (row_clips(&picture), row_clips(&sound)));
    project.redo()?;
    assert_eq!(after, (row_clips(&picture), row_clips(&sound)));
    let saved = dir.path().join("nested.lum");
    project.save(saved.to_string_lossy().into_owned())?;
    let (doc, _) = lumit_project::open(&saved)?;
    assert_eq!(
        lumit_core::sequence::ownership::count_uses(&doc, source.id(), false, 10),
        1
    );
    assert_eq!(
        lumit_core::sequence::ownership::count_uses(&doc, after.0[1].source.id(), false, 10),
        1
    );
    assert_eq!(
        edit.cut_set_link(vec![right], false)?,
        BridgeCutResult::Done
    );
    assert_eq!(
        edit.cut_set_link(vec![right, after.1[1].id], true)?,
        BridgeCutResult::Done
    );
    assert_eq!(edit.cut_make_independent(right)?, BridgeCutResult::Done);
    assert_eq!(row_clips(&sound)[1].source, after.1[1].source);
    project.close()?;
    Ok(())
}

#[test]
fn deleted_artwork_leaves_the_saved_file_but_undo_and_recovery_keep_it(
) -> Result<(), Box<dyn std::error::Error>> {
    use crate::api::cut::place::graphics::native::{BridgeArtwork, BridgeArtworkSpan};
    let dir = tempfile::tempdir()?;
    let _journals = crate::api::state::journals_in(dir.path());
    let project = LumitBridgeState::new_project(None)?;
    let edit = project.new_composition("Cut".into(), None)?;
    let title = edit.create_artwork(
        BridgeArtwork::Title {
            name: "Removed text".into(),
        },
        Some(BridgeArtworkSpan {
            target: None,
            start_frame: 2,
            end_frame: Some(42),
        }),
    )?;
    let id = row_clips(&title.row)[0].source.id();
    let path = dir.path().join("private.lum");
    edit.cut_razor(vec![title.row], 20, true)?;
    for (n, remaining) in [true, false].into_iter().enumerate() {
        let clip = row_clips(&title.row)[0].id;
        assert_eq!(
            edit.cut_delete(vec![clip], false, true)?,
            BridgeCutResult::Done
        );
        project.save(path.to_string_lossy().into_owned())?;
        let (doc, _) = lumit_project::open(&path)?;
        assert_eq!(doc.comp(id).is_some(), remaining, "delete {n}");
    }
    let (mut saved, _) = lumit_project::open(&path)?;
    assert!(!serde_json::to_string(&saved)?.contains("Removed text"));
    project.undo()?;
    assert_eq!(row_clips(&title.row)[0].source.id(), id);
    let journal = project
        .state()?
        .read()
        .map_err(|_| "state")?
        .journal
        .clone();
    let ops = journal
        .lock()
        .map_err(|_| "journal")?
        .as_ref()
        .ok_or("missing journal")?
        .read()?;
    for op in ops {
        lumit_core::ops::apply(&mut saved, &op)?;
    }
    assert!(saved.comp(id).is_some());
    assert!(saved.item_is_used(id));
    project.close()?;
    Ok(())
}

#[test]
fn copying_a_layer_keeps_the_routing_on_its_own_effect() -> Result<(), Box<dyn std::error::Error>> {
    let (project, comp, original, length) = cut_row(2);
    let source = comp.add_bus_layer(None)?;
    original.add_effect("audio_compressor".into())?;
    let effect = original.item()?.effects.first().ok_or("effect missing")?.id;
    let mut routes = original.item()?.audio_routes;
    routes.set_sidechain(effect, Some(source.id()));
    original.commit(lumit_core::ops::Op::SetLayerRoutes {
        comp: comp.id(),
        layer: original.id(),
        routes,
    })?;
    let before = comp.document_revision()?;
    assert!(comp
        .precompose(vec![original.id()], "Invalid".into(), false, false, None)
        .is_err());
    assert_eq!(comp.document_revision()?, before);
    let nested = comp.precompose(
        vec![original.id(), source.id()],
        "Internal".into(),
        false,
        false,
        None,
    )?;
    let nested_id = match nested.item()?.kind {
        lumit_core::model::LayerKind::Precomp { comp } => comp,
        lumit_core::model::LayerKind::Sequence { clips } => clips[0].source.id(),
        _ => return Err("unexpected placement".into()),
    };
    let doc = comp.document()?;
    let inner = doc.comp(nested_id).ok_or("nested composition")?;
    let rack = inner
        .layers
        .iter()
        .find(|l| !l.effects.is_empty())
        .ok_or("compressor")?;
    let key = inner.layers.iter().find(|l| l.is_bus()).ok_or("key bus")?;
    assert_eq!(
        rack.audio_routes.sidechain_for(rack.effects[0].id),
        Some(key.id)
    );
    project.undo()?;
    let effects = original.duplicate_effects(vec![effect])?;
    assert_eq!(
        original.item()?.audio_routes.sidechain_for(effects[0]),
        Some(source.id())
    );
    project.undo()?;
    assert_eq!(original.item()?.audio_routes.sidechains.len(), 1);
    original.commit(lumit_core::ops::Op::SetLayerEffects {
        comp: comp.id(),
        layer: original.id(),
        effects: Vec::new(),
    })?;
    assert!(original.item()?.audio_routes.sidechains.is_empty());
    project.undo()?;
    assert_eq!(
        original.item()?.audio_routes.sidechain_for(effect),
        Some(source.id())
    );
    let copied = comp.paste_layer(original.copy_layer()?, None)?;
    let duplicate = original.duplicate()?;
    let tail = original.split_at(length)?;
    let mut effects = std::collections::BTreeSet::new();
    let mut pieces = std::collections::BTreeSet::new();
    for row in [original, copied, duplicate, tail] {
        let l = row.item()?;
        let fx = l.effects.first().ok_or("effect missing")?;
        assert!(effects.insert(fx.id));
        assert_eq!(l.audio_routes.sidechain_for(fx.id), Some(source.id()));
        for clip in row_clips(&row) {
            assert!(pieces.insert(clip.id));
        }
    }
    let other = project.new_composition("Other".into(), None)?;
    let outside = other.paste_layer(original.copy_layer()?, None)?;
    assert!(outside.item()?.audio_routes.sidechains.is_empty());
    project.close()?;
    Ok(())
}
