//! The Cut edits that move clips somewhere new: nothing is lost on the way, and
//! one undo brings all of it back.

use super::*;
use crate::api::cut::{BridgeCutMove, BridgeCutResult};
use lumit_core::model::LayerKind;
use lumit_core::sequence::ClipSource;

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
fn a_folded_clip_stays_under_a_title_and_on_its_parent() {
    let (_project, comp, top, _) = cut_row(2);
    let row = top.item().expect("row");
    let layers = comp.composition().expect("comp").layers.clone();
    let at = layers.iter().position(|l| l.id == row.id).expect("row");
    comp.add_text_layer(None).expect("title");
    let title = comp.get_layers().expect("layers").remove(0);
    let rig = comp.add_solid_layer(None).expect("rig");
    top.commit(lumit_core::ops::Op::SetLayerParent {
        comp: top.comp_id,
        layer: top.layer_id,
        parent: Some(rig.layer_id),
    })
    .expect("parented");
    let first = row_clips(&top)[0].id;
    comp.cut_clips_to_composition(vec![first], false, "Folded".into())
        .expect("answered")
        .expect("made");
    let after = comp.composition().expect("comp").layers.clone();
    let place = |id: Uuid| after.iter().position(|l| l.id == id).expect("there");
    let made = &after[place(row.id) - 1];
    assert!(!layers.iter().any(|l| l.id == made.id));
    assert_eq!(made.parent, Some(rig.layer_id));
    assert!(place(title.layer_id) < place(made.id));
    assert_eq!(after.len(), layers.len() + 3, "from {at}");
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
            (LayerKind::Sequence { clips }, Some(id)) => {
                clips.iter().any(|c| c.source == ClipSource::Comp(id))
            }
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
            .transition_between(first.layer_id, second.layer_id, kind.into(), None)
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
    below.convert_to_sequenced().expect("a row of clips");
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
    let done = comp.cut_razor(vec![below], 10, false);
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
    comp.set_settings(settings).expect("shortened");
    let duration = || comp.composition().expect("comp").duration.0;
    let short = duration();
    let done = comp.cut_razor(vec![top], length / 2, true);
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
    let done = comp.cut_razor(vec![top], length / 2, true);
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
    top.set_clip_speed(ids[0], 200.0, 200.0).expect("speed");
    comp.cut_copy(vec![ids[0]], false).expect("copied");
    let sound = row_clips(&below);
    let done = comp.cut_paste_attributes(vec![ids[1], sound[0].id]);
    assert_eq!(done.expect("pasted"), BridgeCutResult::Done);
    assert_eq!(row_clips(&top)[1].constant_speed(), Some(2.0));
    assert_eq!(row_clips(&below), sound);
    let done = comp.cut_paste_attributes(vec![sound[0].id]);
    assert_eq!(done.expect("answered"), BridgeCutResult::Nothing);
}

#[test]
fn pasted_attributes_from_a_backwards_clip_stay_inside_the_footage() {
    let _clipboard = clipboard();
    let (_project, comp, top, _) = cut_row(2);
    let ids: Vec<Uuid> = row_clips(&top).iter().map(|c| c.id).collect();
    top.set_clip_speed(ids[0], -100.0, -100.0).expect("turned");
    comp.cut_copy(vec![ids[0]], false).expect("copied");
    let before = row_clips(&top).remove(1);
    let done = comp.cut_paste_attributes(vec![ids[1]]);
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
        let target = comp.get_layers().expect("layers").first().copied();
        let (start, end) = (time(0), time(41_708));
        let done = comp.cut_place(target, &footage, start, end, at, true, false, false, None);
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
    let ids = vec![row_clips(&top)[0].id, row_clips(&below)[0].id];
    let done = comp.cut_trim_to(ids, 5, true, true);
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
    let project = top.project_id;
    let from = BridgeRational { num: 0, den: 1 };
    let footage = FootageReference { project, id };
    let done = comp.cut_replace(clips[1].id, &footage, from, true, true, None);
    assert_eq!(done.expect("replaced"), BridgeCutResult::Done);
    assert_eq!(row_frames(&top), joined);
    assert_ne!(row_clips(&top)[1].id, clips[1].id);
}

#[test]
fn a_ripple_stretch_from_the_head_keeps_the_start() {
    let (_project, comp, top, length) = cut_row(3);
    let middle = row_clips(&top)[1].id;
    let done = comp.cut_stretch(middle, length - 6, 2 * length, true, false);
    assert_eq!(done.expect("stretched"), BridgeCutResult::Done);
    let (a, b) = (2 * length + 6, 3 * length + 6);
    assert_eq!(row_frames(&top), [(0, length), (length, a), (a, b)]);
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
        .move_clip(moved, Some(row), 3, true)
        .expect("moved across");
    let clips = row.get_clips().expect("clips");
    let starts: Vec<i64> = clips.iter().map(|c| c.start_frame).collect();
    assert_eq!(starts, [held.start_frame, 6, 3]);
}
