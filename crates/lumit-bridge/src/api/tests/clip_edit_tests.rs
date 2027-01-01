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
    let blending = lumit_core::model::blending::CompBlending::Display;
    top.commit(Op::SetCompBlending {
        comp: comp.id(),
        blending,
    })
    .expect("set");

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
    let made_as = made.composition().expect("made");
    assert_eq!(made_as.blending, blending);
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
        target = comp.get_layers().expect("layers").first().cloned();
    }
    let rows = comp.get_layers().expect("layers");
    let (row, sound) = (rows[0].clone(), rows[1].clone());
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
    let picture = row_clips(&row);
    assert_eq!(picture.len(), 2);
    assert_eq!(picture[0], clips[0]);
    let wrapper = &picture[1];
    assert_eq!(
        wrapper.source,
        lumit_core::sequence::ClipSource::Comp(child.id())
    );
    let sound_wrapper = rows
        .iter()
        .find(|r| r.id() != sound.id() && r.get_kind().expect("kind") == BridgeLayerKind::Audio)
        .expect("sound placement");
    let placed = row_clips(sound_wrapper);
    assert_eq!(placed.len(), 1);
    assert_eq!(placed[0].source, wrapper.source);
    assert!(!wrapper.audible && placed[0].audible);
    assert!(wrapper.link.is_some());
    assert_eq!(wrapper.link, placed[0].link);
    assert_eq!(
        sound_wrapper.item().expect("wrapper").audio_routes,
        sound.item().expect("original row").audio_routes
    );
    assert!(child.get_layers().expect("inner")[0]
        .item()
        .expect("row")
        .audio_routes
        .is_master());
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
    super::materialize(&below).expect("a row of clips");
    let sound = row_clips(&below)[0].id;
    let done = comp.cut_trim(sound, 0, length, false, false, false, None);
    assert_eq!(done.expect("trimmed"), BridgeCutResult::Done);
    let link = Uuid::now_v7();
    for row in [top.clone(), below.clone()] {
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

use crate::api::cut::place::graphics::{
    native::{BridgeArtwork, BridgeArtworkSpan},
    BridgeGraphicPlacement,
};

fn add_artwork(
    edit: &CompositionReference,
    art: BridgeArtwork,
    target: Option<Uuid>,
    at: i64,
    end: i64,
) -> Result<BridgeGraphicPlacement, BridgeError> {
    let placed = edit.create_artwork(
        art,
        Some(BridgeArtworkSpan {
            target,
            start_frame: at,
            end_frame: Some(end),
        }),
    )?;
    Ok(BridgeGraphicPlacement {
        layer: placed.row,
        clip: placed.clip.ok_or(BridgeError::InvalidLayer)?,
    })
}

mod artwork_tests;
mod length_tests;
mod ownership;
#[cfg(feature = "media")]
mod transfer;

pub(super) fn speed(comp: &CompositionReference, clip: Uuid, percent: f64) {
    let edit = crate::api::cut::selection::BridgeSelectionEdit::Speed {
        clips: vec![clip],
        percent,
        keep_direction: false,
        linked: false,
    };
    assert!(matches!(
        comp.edit_selection(edit, None)
            .map(|outcome| outcome.result),
        Ok(BridgeCutResult::Done)
    ));
}

#[cfg(feature = "media")]
#[test]
fn a_drop_and_its_effects_never_leave_a_partial_selection() -> Result<(), Box<dyn std::error::Error>>
{
    use crate::api::cut::selection::BridgeSelectionEdit as Edit;
    use crate::api::layer::BridgeLayerSwitch;
    use crate::api::streams::BridgeStreamsArrival;
    use lumit_core::time::Rational;
    let folder = tempfile::tempdir()?;
    let project = LumitBridgeState::new_project(None)?;
    let host = project.new_composition("Programme".into(), None)?;
    let mut files = Vec::new();
    for i in 0..3 {
        let path = folder.path().join(format!("take-{i}.wav"));
        std::fs::write(&path, wav(48_000, &vec![1000; 15989]))?;
        files.push(project.import_footage(path.to_string_lossy().into_owned())?);
    }
    let picture = project.import_footage("stand-in.mov".into())?;
    let place = |items, across| Edit::Place {
        footage: items,
        target: None,
        at_frame: 0,
        across,
        sound_only: true,
        insert: false,
        source_drags: None,
        linked: false,
        arrival: BridgeStreamsArrival::First,
    };
    let revision = host.document_revision()?;
    let partial = host.edit_selection(
        place(vec![files[0].clone(), picture], false),
        Some(revision),
    )?;
    assert_eq!(partial.result, BridgeCutResult::MissingStreams);
    assert_eq!(host.document_revision()?, revision);
    assert!(host.get_layers()?.is_empty());
    assert_eq!(
        host.edit_selection(place(files.clone(), false), Some(revision))?
            .result,
        BridgeCutResult::Done
    );
    let row = host.get_layers()?[0].clone();
    let clips = row_clips(&row);
    let duration = Rational::new(15989, 48000)?;
    assert_eq!(clips.len(), 3);
    for (i, clip) in clips.iter().enumerate() {
        assert_eq!(clip.place_start, Rational::new(i as i64 * 15989, 48000)?);
        assert_eq!(clip.place_duration, duration);
    }
    let effect = |clips| Edit::AudioEffect {
        clips,
        name: "audio_compressor".into(),
    };
    let selected: Vec<_> = clips.iter().map(|c| c.id).collect();
    assert_eq!(
        host.edit_selection(effect(selected), None)?.result,
        BridgeCutResult::Done
    );
    assert!(row_clips(&row).iter().all(|c| c.effects.len() == 1));
    project.undo()?;
    assert_eq!(row_clips(&row), clips);
    project.undo()?;
    assert!(host.get_layers()?.is_empty());
    assert_eq!(
        host.edit_selection(place(files, true), None)?.result,
        BridgeCutResult::Done
    );
    let rows = host.get_layers()?;
    assert_eq!(rows.len(), 3);
    rows[2].set_switch(BridgeLayerSwitch::Locked, true)?;
    let frozen = host.document_revision()?;
    let ids = rows.iter().map(|r| row_clips(r)[0].id).collect::<Vec<_>>();
    for action in [
        effect(ids.clone()),
        Edit::Fade {
            clips: ids.clone(),
            end_edge: true,
            frames: 4,
        },
        Edit::Label {
            clips: ids,
            label: Some(2),
        },
    ] {
        let denied = host.edit_selection(action, Some(frozen))?;
        assert_eq!(denied.locked_layer, Some(rows[2].id()));
        assert_eq!(host.document_revision()?, frozen);
    }
    Ok(())
}

#[test]
fn a_cut_clips_map_starts_where_the_clip_does() -> Result<(), Box<dyn std::error::Error>> {
    let (_project, comp, layer) = sequenced_layer();
    let whole = layer.get_info()?;
    layer.cut_clip_at((whole.in_frame + whole.out_frame) / 2)?;
    let clips = layer.get_clips()?;
    assert_eq!(clips.len(), 2);
    let right = clips
        .iter()
        .max_by_key(|c| c.start_frame)
        .ok_or("later half")?;
    assert!(!right.retimed);
    assert!(right.retime.is_none());
    let opens_at = right.source_in.num as f64 / right.source_in.den as f64;
    assert!(
        opens_at > 0.0,
        "the later half starts part way into its media, not at the top of it"
    );

    speed(&comp, right.id, 300.0);
    let ramped = layer
        .get_clips()?
        .into_iter()
        .max_by_key(|c| c.start_frame)
        .ok_or("ramped")?;
    let Some(BridgeScalar::Keyframed(after)) = &ramped.retime else {
        return Err("missing clip map".into());
    };
    assert!(
        (after.first().ok_or("missing first key")?.value - opens_at).abs() < 1e-6,
        "re-speeding pins a clip's first frame, it does not move it          back to the start of the media"
    );
    Ok(())
}

#[test]
fn one_transition_on_two_rows_checks_the_last_row_before_changing_the_first(
) -> Result<(), Box<dyn std::error::Error>> {
    use crate::api::cut::selection::BridgeSelectionEdit as Edit;
    use crate::api::layer::BridgeLayerSwitch;
    let (project, host, top, frame) = cut_row(2);
    let second = host.add_sequence_layer(None)?;
    let old = row_clips(&top);
    assert_eq!(
        host.cut_duplicate(
            old.iter().map(|c| c.id).collect(),
            old[0].id,
            0,
            Some(second.clone()),
            false,
            BridgeCutMove {
                overlap: false,
                ripple: false,
                nudge_ticks: 0,
                transition: None
            }
        )?,
        BridgeCutResult::Done
    );
    let also = row_clips(&second);
    let action = || Edit::TransitionAt {
        layers: vec![top.id(), second.id()],
        frame,
        frames: 10,
        kind: None,
        linked: false,
    };
    second.set_switch(BridgeLayerSwitch::Locked, true)?;
    let revision = host.document_revision()?;
    let refused = host.edit_selection(action(), Some(revision))?;
    assert_eq!(refused.locked_layer, Some(second.id()));
    assert_eq!(host.document_revision()?, revision);
    assert_eq!(row_clips(&top), old);
    second.set_switch(BridgeLayerSwitch::Locked, false)?;
    assert_eq!(
        host.edit_selection(action(), None)?.result,
        BridgeCutResult::Done
    );
    assert_eq!(row_frames(&top), [(0, frame + 5), (frame - 5, 2 * frame)]);
    assert_eq!(row_frames(&top), row_frames(&second));
    project.undo()?;
    assert_eq!(row_clips(&top), old);
    assert_eq!(row_clips(&second), also);
    Ok(())
}

#[test]
fn a_wipe_put_over_a_dissolve_takes_its_fade_away() {
    let (_, comp, _, _) = cut_row(1);
    let second = comp.add_solid_layer(None).expect("a layer");
    let first = comp.add_solid_layer(None).expect("a layer");
    let span = |from: i64, to: i64| {
        let time = |num| BridgeRational { num, den: 1 };
        crate::api::layer::BridgeSpan {
            in_point: time(from),
            out_point: time(to),
            start_offset: time(from),
        }
    };
    first.set_span(span(0, 2)).expect("moved");
    second.set_span(span(1, 3)).expect("moved");
    let opacity = || {
        let item = first.item().expect("read");
        [1.2, 1.5, 1.8].map(|t| item.transform.opacity.value_at(t).round())
    };
    for (kind, seen) in [
        ("blur", [80.0, 50.0, 20.0]),
        ("directional_blur", [100.0, 50.0, 0.0]),
        ("linear_wipe", [100.0, 100.0, 100.0]),
    ] {
        assert!(comp
            .transition_between(first.layer_id, second.layer_id, kind.into(), None, None)
            .expect("put there"));
        assert_eq!(opacity(), seen, "{kind}");
    }
}

#[test]
fn sliding_a_group_moves_its_clips_as_one_block() {
    let (_project, comp, top, length) = cut_row(4);
    let mut clips = row_clips(&top);
    let group = Some(Uuid::now_v7());
    clips[1].group = group;
    clips[2].group = group;
    let (slid, opens) = (clips[1].id, clips[2].source_in);
    top.commit(lumit_core::ops::Op::SetSequenceClips {
        comp: top.comp_id,
        layer: top.layer_id,
        clips,
    })
    .expect("grouped");

    let done = comp.cut_slide(slid, 3, true).expect("answered");
    assert_eq!(done, BridgeCutResult::Done);
    assert_eq!(
        row_frames(&top),
        [
            (0, length + 3),
            (length + 3, 2 * length + 3),
            (2 * length + 3, 3 * length + 3),
            (3 * length + 3, 4 * length)
        ]
    );
    assert_eq!(row_clips(&top)[2].source_in, opens);
}

fn put(row: &LayerReference, clips: Vec<lumit_core::sequence::Clip>) {
    row.commit(Op::SetSequenceClips {
        comp: row.comp_id,
        layer: row.layer_id,
        clips,
    })
    .expect("put");
}

fn with_sound(
    comp: &CompositionReference,
    top: &LayerReference,
    leads: i64,
    length: i64,
) -> LayerReference {
    let lumit_core::sequence::ClipSource::Footage(id) = row_clips(top)[0].source else {
        panic!("a footage clip");
    };
    let project = top.project_id;
    comp.add_audio_layer(&FootageReference { project, id }, None)
        .expect("placed");
    let below = comp.get_layers().expect("layers").remove(0);
    materialize(&below).expect("a row of clips");
    let sound = row_clips(&below)[0].id;
    let done = comp.cut_trim(sound, 0, leads + length, false, false, false, None);
    assert_eq!(done.expect("trimmed"), BridgeCutResult::Done);
    let by = comp.composition().expect("comp").frame_rate;
    let link = Some(Uuid::now_v7());
    let mut seen = row_clips(top);
    seen[0].link = link;
    seen[0].place_start = by.time_of_frame(leads).expect("a time").0;
    put(top, seen);
    let mut heard = row_clips(&below);
    heard[0].link = link;
    put(&below, heard);
    below
}

#[test]
fn a_picture_stays_linked_to_the_sound_that_plays_under_it() {
    let (_project, comp, top, length) = cut_row(1);
    let below = with_sound(&comp, &top, 20, length);
    let done = comp.cut_razor(vec![below.clone()], 10, false);
    assert_eq!(done.expect("cut"), BridgeCutResult::Done);
    let (seen, heard) = (row_clips(&top), row_clips(&below));
    assert_eq!(heard.len(), 2);
    assert_eq!(seen[0].link, heard[1].link);
    assert_ne!(seen[0].link, heard[0].link);
}

#[test]
fn freezing_a_first_frame_holds_sound_that_started_before_it() {
    let (_project, comp, top, length) = cut_row(1);
    let below = with_sound(&comp, &top, 20, length);
    let picture = row_clips(&top)[0].id;
    let done = comp.cut_freeze(picture, 20, 12, true);
    assert_eq!(done.expect("frozen"), BridgeCutResult::Done);
    assert_eq!(row_frames(&top), [(20, 32), (32, 32 + length)]);
    assert_eq!(row_frames(&below), [(0, 20), (32, 32 + length)]);
}

#[test]
fn an_edit_leaves_a_shortened_composition_its_length() {
    let (_project, comp, top, length) = cut_row(3);
    let mut settings = comp.get_settings().expect("settings");
    settings.duration = BridgeRational { num: 3, den: 1 };
    comp.set_settings(settings, None).expect("shortened");
    let duration = || comp.composition().expect("comp").duration.0;
    let short = duration();
    let done = comp.cut_razor(vec![top.clone()], length / 2, true);
    assert_eq!(done.expect("cut"), BridgeCutResult::Done);
    assert_eq!(duration(), short);
}

#[test]
fn a_cut_takes_the_rest_of_its_group_along() {
    let (_project, comp, top, length) = cut_row(2);
    let mut clips = row_clips(&top);
    let group = Some(Uuid::now_v7());
    clips[0].group = group;
    clips[1].group = group;
    put(&top, clips);
    let done = comp.cut_razor(vec![top.clone()], length / 2, true);
    assert_eq!(done.expect("cut"), BridgeCutResult::Done);
    let groups: Vec<_> = row_clips(&top).iter().map(|c| c.group).collect();
    assert_eq!(groups[0], group);
    assert!(groups[1].is_some() && groups[1] != group);
    assert_eq!(groups[1], groups[2]);
}

#[test]
fn a_linked_edge_is_not_pulled_over_the_neighbour_on_its_own_row() {
    let (_project, comp, top, length) = cut_row(2);
    let below = comp.add_sequence_layer(None).expect("a row");
    let mut clips = row_clips(&top);
    let above = [clips[0].id, clips[1].id];
    clips.iter_mut().for_each(|c| c.id = Uuid::now_v7());
    let under = [clips[0].id, clips[1].id];
    put(&below, clips);
    let done = comp.cut_trim(under[0], 0, length - 4, false, false, false, None);
    assert_eq!(done.expect("trimmed"), BridgeCutResult::Done);
    let grouped = |i: usize| {
        for (row, clips) in [(&top, above), (&below, under)] {
            row.set_clip_group(clips[1 - i], None).expect("alone");
            row.set_clip_group(clips[i], Some(Uuid::from_u128(1)))
                .expect("grouped");
        }
    };

    grouped(1);
    let rolled = |linked| comp.cut_roll(above[1], false, length - 8, linked);
    assert_eq!(rolled(true).expect("answered"), BridgeCutResult::Overlap);
    assert_eq!(rolled(false).expect("answered"), BridgeCutResult::Done);

    grouped(0);
    for (clip, start, end) in [
        (under[0], 0, length - 14),
        (under[1], length - 12, 2 * length),
    ] {
        let done = comp.cut_trim(clip, start, end, false, false, false, None);
        assert_eq!(done.expect("trimmed"), BridgeCutResult::Done);
    }
    let pulled = comp.cut_trim(above[0], 0, length, true, true, false, None);
    assert_eq!(pulled.expect("answered"), BridgeCutResult::Overlap);
}

#[test]
fn a_dissolve_over_the_whole_of_a_short_clip_comes_off() {
    let (_project, comp, top, length) = cut_row(3);
    let mut clips = row_clips(&top);
    let (going, short) = (clips[0].id, clips[1].id);
    clips.swap(1, 2);
    put(&top, clips);
    let done = comp.cut_trim(short, length, length + 4, true, false, false, None);
    assert_eq!(done.expect("trimmed"), BridgeCutResult::Done);
    let dissolve = |frames| {
        let done = comp.cut_transition(going, true, frames, false);
        assert_eq!(done.expect("answered"), BridgeCutResult::Done);
        let clips = row_clips(&top);
        let of = |id| clips.iter().find(|c| c.id == id).expect("there").clone();
        (of(going).place_end(), of(short))
    };
    let (end, over) = dissolve(12);
    assert_eq!(end, over.place_end());
    let (end, off) = dissolve(0);
    assert_eq!(end, off.place_start);
}

#[test]
fn pasted_attributes_of_a_picture_leave_the_sound_alone() {
    let _clipboard = clipboard();
    let (_project, comp, top, length) = cut_row(2);
    let below = with_sound(&comp, &top, 0, length);
    let ids: Vec<Uuid> = row_clips(&top).iter().map(|c| c.id).collect();
    speed(&comp, ids[0], 200.0);
    comp.cut_copy(vec![ids[0]], false).expect("copied");
    let sound = row_clips(&below);
    let done = attributes::paste(&comp, ids[0], vec![ids[1], sound[0].id], true);
    assert_eq!(done.expect("pasted"), BridgeCutResult::Done);
    assert_eq!(row_clips(&top)[1].constant_speed(), Some(2.0));
    assert_eq!(row_clips(&below), sound);
    let done = attributes::paste(&comp, ids[0], vec![sound[0].id], true);
    assert_eq!(done.expect("answered"), BridgeCutResult::Nothing);
}

#[test]
fn pasted_attributes_from_a_backwards_clip_stay_inside_the_footage() {
    let _clipboard = clipboard();
    let (_project, comp, top, _) = cut_row(2);
    let ids: Vec<Uuid> = row_clips(&top).iter().map(|c| c.id).collect();
    speed(&comp, ids[0], -100.0);
    comp.cut_copy(vec![ids[0]], false).expect("copied");
    let before = row_clips(&top).remove(1);
    let done = attributes::paste(&comp, ids[0], vec![ids[1]], true);
    assert_eq!(done.expect("pasted"), BridgeCutResult::Done);
    let after = row_clips(&top).remove(1);
    assert_eq!(
        (after.source_in, after.source_out),
        (before.source_out, before.source_in)
    );
}

#[test]
fn an_edge_between_frames_stays_put_when_the_other_is_trimmed() {
    let (_project, comp, top, length) = cut_row(1);
    let mut clips = row_clips(&top);
    let start = lumit_core::time::Rational::new(1, 1000).expect("a time");
    clips[0].place_start = start;
    put(&top, clips.clone());
    let done = comp.cut_trim(clips[0].id, 0, length - 5, false, false, false, None);
    assert_eq!(done.expect("trimmed"), BridgeCutResult::Done);
    assert_eq!(row_clips(&top)[0].place_start, start);
    assert_eq!(row_clips(&top)[0].source_in, clips[0].source_in);
}

#[test]
fn a_frozen_template_plays_on_from_the_frame_it_was_held_at() {
    let (project, comp, top, length) = cut_row(1);
    let title = project
        .new_composition("Title".into(), None)
        .expect("a comp");
    let state = project.state().expect("state");
    let title = {
        let state = state.write().expect("write");
        let doc = state.store.snapshot();
        let index = doc
            .items
            .iter()
            .position(|i| i.id() == title.id())
            .expect("there");
        let Some(ProjectItem::Composition(held)) = doc.items.get(index) else {
            panic!("a composition");
        };
        let mut made = (**held).clone();
        made.id = Uuid::now_v7();
        made.extra.insert(
            lumit_core::model::Composition::TEMPLATE_KEY.into(),
            serde_json::json!({ "intro": [1, 2], "outro": [29, 1] }),
        );
        let id = made.id;
        let item = Box::new(ProjectItem::Composition(made.into()));
        state
            .store
            .commit(Op::AddItem { index, item })
            .expect("added");
        id
    };
    let mut clips = row_clips(&top);
    clips[0].source = lumit_core::sequence::ClipSource::Comp(title);
    put(&top, clips.clone());

    let done = comp.cut_freeze(clips[0].id, length / 2, 12, true);
    assert_eq!(done.expect("frozen"), BridgeCutResult::Done);
    let after = row_clips(&top);
    let zero = lumit_core::time::Rational::ZERO;
    assert_eq!(after[0].source_in, zero);
    assert_eq!(after[0].source_out, after[1].source_in);
    assert_eq!(after[1].source_in, after[2].source_in);
    assert_eq!(after[2].source_out.to_f64(), 30.0);
    assert!((after[1].source_in.to_f64() - 29.0).abs() < 1e-3);
}

#[test]
fn a_second_insert_leaves_the_clip_before_it_whole() {
    let project = LumitBridgeState::new_project(None).expect("a new project");
    let comp = project.new_composition("Scene".into(), None).expect("comp");
    let file = "C:/clips/shot.mov".into();
    let footage = project.import_footage(file).expect("imported");
    let fps = comp.composition().expect("comp").frame_rate.fps();
    let time = |num| BridgeRational { num, den: 10_000 };
    for (at, clips) in [(0, 1), ((4.1708 * fps).round() as i64, 2)] {
        let target = comp.get_layers().expect("layers").first().cloned();
        let (start, end) = (time(0), time(41_708));
        let done = comp.cut_place(target, &footage, start, end, at, true, false, None);
        assert_eq!(done.expect("placed"), BridgeCutResult::Done);
        let row = comp.get_layers().expect("layers").remove(0);
        assert_eq!(row_clips(&row).len(), clips);
    }
}

#[test]
fn a_clips_effects_are_keyed_from_the_clips_start() {
    use crate::api::layer::InstanceHome;
    use lumit_core::time::Rational;
    let (_project, _comp, top, length) = cut_row(2);
    let second = InstanceHome::Clip(row_clips(&top)[1].id);
    let at = |home| top.own_time(home, length).expect("a time");
    assert_eq!(at(&second), Rational::ZERO);
    assert_eq!(
        at(&InstanceHome::Effects),
        Rational::new(2, 1).expect("2 s")
    );
}

#[test]
fn trimming_linked_clips_to_the_playhead_closes_the_gap_once() {
    let (project, comp, top, length) = cut_row(2);
    let below = with_sound(&comp, &top, 0, length);
    let done = comp.cut_trim(row_clips(&top)[0].id, 5, length, true, true, false, None);
    assert_eq!(done.expect("trimmed"), BridgeCutResult::Done);
    assert_eq!(
        row_frames(&top),
        [(0, length - 5), (length - 5, 2 * length - 5)]
    );
    assert_eq!(row_frames(&below), [(0, length - 5)]);
    project.undo().expect("undone");
    assert_eq!(row_frames(&top), [(0, length), (length, 2 * length)]);
}

#[test]
fn replacing_a_clip_keeps_the_dissolves_either_side() {
    let (_project, comp, top, length) = cut_row(3);
    let by = comp.composition().expect("comp").frame_rate;
    let mut clips = row_clips(&top);
    for (n, clip) in clips.iter_mut().enumerate() {
        let start = n as i64 * (length - 4);
        clip.place_start = by.time_of_frame(start).expect("a time").0;
    }
    put(&top, clips.clone());
    let joined = row_frames(&top);
    let lumit_core::sequence::ClipSource::Footage(id) = clips[1].source else {
        panic!("a footage clip");
    };
    let done = comp
        .edit_selection(
            crate::api::cut::selection::BridgeSelectionEdit::Replace {
                clip: clips[1].id,
                footage: id,
                source_in: BridgeRational { num: 0, den: 1 },
                linked: true,
            },
            None,
        )
        .map(|o| o.result);
    assert_eq!(done.expect("replaced"), BridgeCutResult::Done);
    assert_eq!(row_frames(&top), joined);
    let swapped = row_clips(&top)[1].clone();
    assert_eq!(swapped.id, clips[1].id);
    assert_eq!(swapped.source_in, lumit_core::time::Rational::ZERO);
}

#[test]
fn a_ripple_stretch_from_the_head_keeps_the_start() {
    let (_project, comp, top, length) = cut_row(3);
    let middle = row_clips(&top)[1].id;
    let done = comp
        .edit_selection(
            crate::api::cut::selection::BridgeSelectionEdit::Stretch {
                clips: vec![middle],
                frames: length + 6,
                from_start: true,
                ripple: true,
                linked: false,
            },
            None,
        )
        .map(|o| o.result);
    assert_eq!(done.expect("stretched"), BridgeCutResult::Done);
    let (a, b) = (2 * length + 6, 3 * length + 6);
    assert_eq!(row_frames(&top), [(0, length), (length, a), (a, b)]);
}

#[test]
fn a_ripple_stretch_finds_its_clips_after_another_is_taken_out() {
    use lumit_core::time::Rational;
    let (project, comp, top, length) = cut_row(2);
    let below = comp.add_sequence_layer(None).expect("a second row");
    let second = |n| Rational::new(n, 1).expect("a time");
    let mut held = row_clips(&top)[0].clone();
    held.id = Uuid::now_v7();
    let mut covered = held.clone();
    covered.id = Uuid::now_v7();
    covered.place_start = second(3);
    covered.place_duration = second(1);
    covered.source_out = second(2);
    put(&below, vec![covered, held.clone()]);
    let before = (row_clips(&top), row_clips(&below));

    let done = comp
        .edit_selection(
            crate::api::cut::selection::BridgeSelectionEdit::Stretch {
                clips: vec![row_clips(&top)[1].id, held.id],
                frames: length / 2,
                from_start: false,
                ripple: true,
                linked: false,
            },
            None,
        )
        .map(|o| o.result);
    assert_eq!(done.expect("stretched"), BridgeCutResult::Done);
    let half = length / 2;
    assert_eq!(row_frames(&top), [(0, half), (half, length)]);
    assert_eq!(row_frames(&below), [(0, half)]);
    assert_eq!(row_clips(&below)[0].id, held.id);
    project.undo().expect("undone");
    assert_eq!((row_clips(&top), row_clips(&below)), before);
}

#[test]
fn a_clip_dropped_before_a_rows_own_start_lands_there() {
    let (project, comp, row) = offset_audio_row();
    let held = row.get_clips().expect("clips").remove(0);
    let footage = project
        .import_footage("C:/clips/voice.wav".into())
        .expect("imported");
    let other = comp.add_sequence_layer(None).expect("a second row");
    other.add_clip(&footage, 40, true).expect("dropped");
    let moved = row_clips(&other)[0].id;
    row.add_clip(&footage, 6, true).expect("dropped");
    other
        .move_clip(moved, Some(row.clone()), 3, true)
        .expect("moved across");
    let clips = row.get_clips().expect("clips");
    let starts: Vec<i64> = clips.iter().map(|c| c.start_frame).collect();
    assert_eq!(starts, [held.start_frame, 6, 3]);
}

#[test]
fn a_folded_clip_stays_under_a_title() {
    let (_project, comp, top, _) = cut_row(2);
    let row = top.item().expect("row");
    let layers = comp.composition().expect("comp").layers.clone();
    let at = layers.iter().position(|l| l.id == row.id).expect("row");
    comp.add_text_layer(None).expect("title");
    let title = comp.get_layers().expect("layers").remove(0);
    top.commit(Op::SetLayerVolume {
        comp: top.comp_id,
        layer: top.layer_id,
        slot: None,
        animation: lumit_core::anim::Property::fixed(-6.0).animation,
    })
    .expect("set");
    let first = row_clips(&top)[0].id;
    comp.cut_clips_to_composition(vec![first], false, "Folded".into())
        .expect("answered")
        .expect("made");
    let after = comp.composition().expect("comp").layers.clone();
    let place = |id: Uuid| after.iter().position(|l| l.id == id).expect("there");
    let made = &after[place(row.id) - 1];
    assert!(!layers.iter().any(|l| l.id == made.id));
    assert!(place(title.layer_id) < place(made.id));
    assert_eq!(after.len(), layers.len() + 2, "from {at}");
}

#[test]
fn a_folded_clips_track_volume_acts_once() {
    let (_project, comp, top, _) = cut_row(2);
    let quiet = lumit_core::anim::Property::fixed(-6.0);
    top.commit(Op::SetLayerVolume {
        comp: top.comp_id,
        layer: top.layer_id,
        slot: None,
        animation: quiet.animation.clone(),
    })
    .expect("set");
    let first = row_clips(&top)[0].id;
    let made = comp
        .cut_clips_to_composition(vec![first], false, "Folded".into())
        .expect("answered")
        .expect("made");
    let volumes = |c: &CompositionReference, holds: Option<Uuid>| {
        let comp = c.composition().expect("comp");
        let plays = |l: &&lumit_core::model::Layer| match (&l.kind, holds) {
            (_, None) => true,
            (lumit_core::model::LayerKind::Sequence { clips }, Some(id)) => clips
                .iter()
                .any(|c| c.source == lumit_core::sequence::ClipSource::Comp(id)),
            _ => false,
        };
        let rows = comp.layers.iter().filter(plays);
        rows.map(|l| l.volume_db.clone()).collect::<Vec<_>>()
    };
    assert_eq!(volumes(&made, None), [quiet]);
    assert_eq!(
        volumes(&comp, Some(made.id())),
        [lumit_core::anim::Property::zero()]
    );
}

#[test]
fn a_clip_pasted_in_another_project_brings_its_footage() {
    use lumit_core::sequence::ClipSource;
    let _clipboard = clipboard();
    let (from, comp, top, length) = cut_row(1);
    let other = from
        .import_footage("C:/clips/other.mov".into())
        .expect("imported");
    let span = |num| BridgeRational { num, den: 1 };
    let placed = comp.cut_place(
        Some(top.clone()),
        &other,
        span(1),
        span(3),
        length,
        false,
        true,
        None,
    );
    assert_eq!(placed.expect("placed"), BridgeCutResult::Done);
    let ids = row_clips(&top).iter().map(|c| c.id).collect();
    comp.cut_copy(ids, false).expect("copied");
    from.close().expect("closed");

    let (project, comp, _, length) = cut_row(1);
    let files = || {
        let doc = comp.document().expect("read");
        let names = doc.items.iter().filter_map(|item| match item {
            ProjectItem::Footage(f) => Some((f.id, f.media.absolute_path.clone())),
            _ => None,
        });
        names.collect::<Vec<_>>()
    };
    let had = files();
    for n in 1..3 {
        let pasted = comp.cut_paste(2 * n * length, None).expect("pasted");
        assert_eq!(pasted.result, BridgeCutResult::Done);
        let files = files();
        assert_eq!(files.len(), 2, "the file it had is used again");
        assert_eq!(files[0], had[0]);
        assert_eq!(files[1].1, "C:/clips/other.mov");
        let top = comp.get_layers().expect("layers").remove(0);
        let clips = row_clips(&top);
        let shown: Vec<_> = clips[clips.len() - 2..].iter().map(|c| c.source).collect();
        assert_eq!(
            shown,
            [
                ClipSource::Footage(files[0].0),
                ClipSource::Footage(files[1].0)
            ]
        );
    }
    project.undo().expect("undone");
    project.undo().expect("undone");
    assert_eq!(files(), had, "one step each");
}
