use super::*;
use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
use lumit_core::model::{EffectValue, LayerKind};
use lumit_core::time::Rational;

fn second_at(second: i64) -> Rational {
    Rational::new(second, 1).expect("a time")
}

pub(super) fn keyed(interp: SideInterp, pairs: [(i64, f64); 2]) -> Property {
    let keys = pairs.map(|(second, value)| Keyframe {
        time: second_at(second),
        value,
        interp_in: interp,
        interp_out: interp,
    });
    Property {
        animation: Animation::Keyframed(keys.into()),
        ..Property::zero()
    }
}

#[test]
fn what_is_done_at_the_playhead_reads_a_slowed_groups_moment() {
    let project = LumitBridgeState::new_project(None).expect("a new project");
    let inner = project.new_composition("Inner".into(), None).expect("comp");
    let comp = project.new_composition("Scene".into(), None).expect("comp");
    let shot = comp.add_precomp_layer(&inner, None, None).expect("nested");
    let camera = comp.add_camera_layer(None).expect("a camera");
    let words = comp.add_text_layer(None).expect("a text layer");

    shot.add_effect("stabilise".into()).expect("stabilise");
    let effect = shot.item().expect("layer").effects[0].id;
    camera
        .commit(Op::SetTransformProperty {
            comp: comp.id,
            layer: camera.layer_id,
            prop: lumit_core::model::TransformProp::PositionX,
            animation: keyed(SideInterp::Linear, [(0, 0.0), (10, 100.0)]).animation,
        })
        .expect("a moving camera");
    let mut text = words.get_text().expect("read").expect("text");
    text.keys = Some(crate::api::text_keys::BridgeTextKeys {
        words: vec!["A".into(), "BCD".into()],
        index: BridgeScalar::read_at(
            &keyed(SideInterp::Hold, [(0, 0.0), (1, 1.0)]),
            Rational::ZERO,
        ),
    });
    words.set_text(text).expect("set");

    let ids = [&shot, &camera, &words].map(|l| l.layer_id).to_vec();
    let group = comp.group_layers(ids, "Slow".into()).expect("grouped");
    shot.commit(Op::SetGroupRetime {
        comp: comp.id,
        group,
        retime: Some(keyed(SideInterp::Linear, [(0, 0.0), (10, 5.0)])),
    })
    .expect("slowed");

    let rate = comp.composition().expect("comp").frame_rate;
    let second = rate.frame_at(lumit_core::time::CompTime(second_at(1)));
    let (frame, shown) = (second / 2 * 3, second / 2 * 3 / 2);
    let at = rate.time_of_frame(shown).expect("time").0.to_f64();

    let source = crate::api::roto::roto_source_frame(shot.clone(), frame).expect("a frame");
    assert_eq!(source, shown, "a brush stroke's frame");
    assert_eq!(shot.nested_entry_frame(frame).expect("entry"), Some(shown));

    let playhead = u64::try_from(frame).expect("a frame");
    let use_frame = "use_frame".to_owned();
    crate::api::track::fire_effect_action(shot.clone(), effect, use_frame, Some(playhead))
        .expect("pressed");
    let item = shot.item().expect("layer");
    let Some(EffectValue::Float(reference)) = item.effects[0].param("reference") else {
        panic!("no reference");
    };
    assert!((reference.value_at(0.0) - at).abs() < 1e-6, "the reference");

    let mut scene = comp.composition().expect("comp").clone();
    let ends = [0, 2].map(|s| lumit_core::time::CompTime(second_at(s)));
    scene.work_area = Some((ends[0], ends[1]));
    let mut limited = item.effects[0].clone();
    let frames = limited.params.iter_mut().find(|p| p.id == "frames");
    frames.expect("a Frames row").value = EffectValue::Choice(2);
    let span = lumit_core::planes::source_span(&limited, Some(&item), &scene);
    let last = rate.time_of_frame(second * 2 - 1).expect("time").0.to_f64();
    let (from, to) = span.expect("a span");
    assert!(
        from == 0.0 && (to - last / 2.0).abs() < 1e-6,
        "{from} to {to}"
    );

    let pose = camera.camera_own_pose_at(playhead).expect("read");
    let x = pose.expect("a camera").x;
    assert!((x - at * 10.0).abs() < 1e-6, "the camera is at {x}");

    use crate::api::cut::attributes::{
        AttributeMode, AttributeTiming, BridgeAttributeOptions, BridgeAttributeTargets,
    };
    let one = |layer: &LayerReference| BridgeAttributeTargets {
        clips: Vec::new(),
        layers: vec![layer.layer_id],
    };
    let copied = comp.copy_attributes(one(&camera), frame).expect("copied");
    let options = BridgeAttributeOptions {
        keys: vec!["transform/position".into()],
        timing: AttributeTiming::Preserve,
        animation: false,
        mode: AttributeMode::Update,
        matches: Default::default(),
    };
    let revision = comp.document_revision().expect("revision");
    comp.paste_selected_attributes(&copied, one(&shot), revision, options)
        .expect("pasted");
    let x = shot.item().expect("layer").transform.position_x;
    assert!((x.value_at(0.0) - at * 10.0).abs() < 1e-6, "pasted {x:?}");

    let shapes = words.create_shapes(frame, false).expect("outlines");
    let LayerKind::Shape { contents } = shapes.item().expect("copy").kind else {
        panic!("the copy is not a shape layer");
    };
    assert_eq!(contents.len(), 1, "the word on screen");
}

#[test]
fn a_layer_in_a_slowed_group_tells_the_frame_it_shows() {
    let project = LumitBridgeState::new_project(None).expect("a new project");
    let comp = project.new_composition("Scene".into(), None).expect("comp");
    let title = comp.add_text_layer(None).expect("a text layer");
    let other = comp.add_text_layer(None).expect("a text layer");
    assert!(comp.shown_frames(0, 8).expect("read").is_empty());

    let group = comp.group_layers(vec![title.layer_id], "Slow".into());
    title
        .commit(Op::SetGroupRetime {
            comp: comp.id,
            group: group.expect("grouped"),
            retime: Some(keyed(SideInterp::Linear, [(0, 0.0), (10, 5.0)])),
        })
        .expect("slowed");

    let shown = comp.shown_frames(20, 4).expect("read");
    let [slowed] = &shown[..] else {
        panic!("one retimed group");
    };
    assert_eq!(slowed.layers, [title.layer_id]);
    let whole = comp.time_of_frame(10).expect("time");
    assert_eq!(
        (slowed.times[0].num, slowed.times[0].den),
        (whole.num, whole.den)
    );

    let odd = comp.time_of_frame(21).expect("time");
    let odd = Rational::new(odd.num, odd.den).expect("a time").to_f64();
    let cut = |layer: &LayerReference| {
        let tail = layer.split_at(21).expect("cut under the playhead");
        tail.item().expect("the tail").in_point.0.to_f64()
    };
    assert!((cut(&title) - odd / 2.0).abs() < 1e-6);
    assert!((cut(&other) - odd).abs() < 1e-6);
}

#[test]
fn closing_time_in_a_slowed_group_moves_the_other_tracks_by_what_is_seen() {
    use crate::api::cut::BridgeCutResult::Done;
    let (project, comp, slow, length) = cut_row(2);
    let LayerKind::Sequence { clips } = slow.item().expect("row").kind else {
        panic!("a Sequence layer");
    };
    let lumit_core::sequence::ClipSource::Footage(id) = clips[0].source else {
        panic!("footage");
    };
    let shot = FootageReference {
        project: comp.project,
        id,
    };
    let place = |target: Option<LayerReference>, insert: bool| {
        let second = |num| BridgeRational { num, den: 1 };
        let done = comp.cut_place(
            target,
            &shot,
            second(1),
            second(3),
            2 * length,
            insert,
            true,
            None,
        );
        assert_eq!(done.expect("placed"), Done);
    };
    place(None, false);
    let plain = comp.get_layers().expect("layers").remove(0);
    let group = comp.group_layers(vec![slow.layer_id], "Slow".into());
    slow.commit(Op::SetGroupRetime {
        comp: comp.id,
        group: group.expect("grouped"),
        retime: Some(keyed(SideInterp::Linear, [(0, 0.0), (10, 5.0)])),
    })
    .expect("slowed");
    let starts = |row: &LayerReference| -> Vec<i64> {
        row_frames(row)
            .into_iter()
            .map(|(start, _)| start)
            .collect()
    };
    let first = clips[0].id;

    let transition = crate::api::cut::selection::BridgeSelectionEdit::TransitionAt {
        layers: vec![slow.id(), plain.id()],
        frame: 2 * length,
        frames: 10,
        kind: None,
        linked: false,
    };
    let before = (row_clips(&slow), row_clips(&plain));
    let edited = comp.edit_selection(transition, None).expect("edit");
    assert_eq!(edited.result, Done);
    assert_eq!(
        row_frames(&slow),
        [(0, length + 5), (length - 5, 2 * length)]
    );
    assert_ne!(row_clips(&plain), before.1);
    project.undo().expect("undo");
    assert_eq!((row_clips(&slow), row_clips(&plain)), before);

    {
        let _clipboard = clipboard();
        let done = comp.cut_edit_region(length, length + 12, false, true, true, true);
        assert_eq!(done.expect("cut"), Done);
        let paste = comp.cut_ripple_paste(length, Some(slow.clone()));
        assert_eq!(paste.expect("pasted").result, Done);
        assert_eq!(starts(&slow), [0, length / 2, length / 2 + 6, length]);
        assert_eq!(starts(&plain), [2 * length]);
        let pasted = row_clips(&slow);
        let piece = pasted
            .iter()
            .find(|c| c.place_start == second_at(1))
            .expect("pasted piece");
        assert_eq!(piece.source_in, second_at(2));
        project.undo().expect("undo paste");
        project.undo().expect("undo cut");
        assert_eq!((row_clips(&slow), row_clips(&plain)), before);
    }

    let at = 4 * length + 12;
    let added = comp
        .cut_insert_adjustment(Some(slow.id()), at, Some(at + 24))
        .expect("adjustment");
    assert_eq!(added.layer.id(), slow.id());
    assert_eq!(row_frames(&slow)[2], (at / 2, at / 2 + 12));
    project.undo().expect("undo adjustment");
    assert_eq!((row_clips(&slow), row_clips(&plain)), before);

    let tied = Uuid::now_v7();
    slow.set_clip_group(clips[1].id, Some(tied)).expect("group");
    plain
        .set_clip_group(before.1[0].id, Some(tied))
        .expect("group");
    let next = clips[1].id;
    let how = crate::api::cut::BridgeCutMove {
        overlap: false,
        ripple: false,
        nudge_ticks: 0,
        transition: None,
    };
    let done = comp.cut_move(vec![next], next, 6, None, true, how);
    assert_eq!(done.expect("moved"), Done);
    assert_eq!(starts(&slow), [0, length + 6]);
    assert_eq!(starts(&plain), [2 * length + 12]);
    project.undo().expect("undo move");
    let done = comp.cut_slide(next, 6, true);
    assert_eq!(done.expect("slid"), Done);
    assert_eq!(starts(&slow), [0, length + 6]);
    assert_eq!(starts(&plain), [2 * length + 12]);
    project.undo().expect("undo slide");
    let done = comp.cut_trim(next, length + 6, 2 * length, false, true, false, None);
    assert_eq!(done.expect("trimmed"), Done);
    assert_eq!(starts(&slow), [0, length + 6]);
    assert_eq!(starts(&plain), [2 * length + 12]);
    project.undo().expect("undo trim");
    let done = comp.cut_roll(next, false, length + 6, true);
    assert_eq!(done.expect("rolled"), Done);
    assert_eq!(starts(&slow), [0, length + 6]);
    assert_eq!(starts(&plain), [2 * length + 12]);
    project.undo().expect("undo roll");

    let cut = 2 * length + 12;
    let done = comp.cut_razor(vec![slow.clone()], cut, true);
    assert_eq!(done.expect("split"), Done);
    assert_eq!(starts(&slow), [0, length, length + 6]);
    assert_eq!(starts(&plain), [2 * length, cut]);
    let tail = row_clips(&slow)[2].group;
    assert!(tail.is_some() && tail != Some(tied));
    assert_eq!(row_clips(&plain)[1].group, tail);
    for _ in 0..3 {
        project.undo().expect("undo");
    }
    assert_eq!((row_clips(&slow), row_clips(&plain)), before);

    let done = comp.cut_trim(first, 0, length - 6, true, false, false, None);
    assert_eq!(done.expect("trimmed"), Done);
    assert_eq!(starts(&slow), [0, length - 6]);
    assert_eq!(starts(&plain), [2 * length - 12]);
    project.undo().expect("undo");

    let done = comp.cut_delete(vec![first], true, false);
    assert_eq!(done.expect("deleted"), Done);
    assert_eq!((starts(&slow), starts(&plain)), (vec![0], vec![0]));
    project.undo().expect("undo");

    let done = comp.cut_delete(vec![first], false, false);
    assert_eq!(done.expect("lifted"), Done);
    let done = comp.cut_close_gap(&plain, 0);
    assert_eq!(done.expect("closed"), Done);
    assert_eq!((starts(&slow), starts(&plain)), (vec![0], vec![0]));
    project.undo().expect("undo");
    project.undo().expect("undo");

    place(Some(slow.clone()), true);
    assert_eq!(starts(&slow), [0, length, 2 * length]);
    assert_eq!(starts(&plain), [4 * length]);
}

#[test]
fn particle_handles_stand_where_a_slowed_group_shows_them() {
    let project = LumitBridgeState::new_project(None).expect("a new project");
    let comp = project.new_composition("Scene".into(), None).expect("comp");
    let layer = comp.add_solid_layer(None).expect("a solid");
    layer.add_effect("particulate".into()).expect("particles");
    let mut effects = layer.item().expect("layer").effects;
    let effect = effects[0].id;
    let mut rows = effects[0].params.iter_mut();
    let row = rows.find(|p| p.id == "emitter_position_x");
    row.expect("the emitter's row").value =
        EffectValue::Float(keyed(SideInterp::Linear, [(0, 0.0), (10, 500.0)]));
    layer
        .commit(Op::SetLayerEffects {
            comp: comp.id,
            layer: layer.layer_id,
            effects,
        })
        .expect("a moving emitter");

    let wires = |frame| {
        let read = layer.get_particle_wires(effect, frame, Vec::new());
        read.expect("read").expect("wires").handles
    };
    let (early, late) = (wires(30), wires(60));
    assert_ne!(early, late);

    let group = comp.group_layers(vec![layer.layer_id], "Slow".into());
    layer
        .commit(Op::SetGroupRetime {
            comp: comp.id,
            group: group.expect("grouped"),
            retime: Some(keyed(SideInterp::Linear, [(0, 0.0), (10, 5.0)])),
        })
        .expect("slowed");
    assert_eq!(wires(60), early);
}

#[test]
fn learn_and_a_window_track_read_a_slowed_groups_own_time() {
    let project = LumitBridgeState::new_project(None).expect("a new project");
    let inner = project.new_composition("Inner".into(), None).expect("comp");
    let comp = project.new_composition("Scene".into(), None).expect("comp");
    let shot = comp.add_precomp_layer(&inner, None, None).expect("nested");
    let group = comp
        .group_layers(vec![shot.layer_id], "Slow".into())
        .expect("grouped");
    shot.commit(Op::SetGroupRetime {
        comp: comp.id,
        group,
        retime: Some(keyed(SideInterp::Linear, [(0, 0.0), (100, 50.0)])),
    })
    .expect("slowed");

    let mut item = shot.item().expect("layer").clone();
    item.out_point = lumit_core::time::CompTime(second_at(100));
    let mut scene = comp.composition().expect("comp").clone();
    let rate = scene.frame_rate;
    let frame = rate.frame_at(lumit_core::time::CompTime(second_at(80)));
    let playhead = u64::try_from(frame).expect("a frame");
    let learn = |scene: &lumit_core::model::Composition| {
        crate::api::denoise::learn_stretch(scene, &item, playhead).expect("a stretch")
    };
    scene.work_area = None;
    assert_eq!(learn(&scene), (25.0, 55.0, false), "around second 40");
    let ends = [20, 40].map(|s| lumit_core::time::CompTime(second_at(s)));
    scene.work_area = Some((ends[0], ends[1]));
    assert_eq!(learn(&scene), (10.0, 20.0, true), "the work area");

    let listed = &comp.shots().expect("shots")[0];
    let length = rate.frame_at(shot.item().expect("layer").out_point);
    assert_eq!(
        (listed.start_frame, listed.end_frame),
        (0, length),
        "cut by the comp's end"
    );
    shot.set_span(crate::api::layer::BridgeSpan {
        in_point: comp.time_of_frame(10).expect("a time"),
        out_point: comp.time_of_frame(40).expect("a time"),
        start_offset: comp.time_of_frame(0).expect("a time"),
    })
    .expect("trimmed");
    let listed = &comp.shots().expect("shots")[0];
    assert_eq!((listed.start_frame, listed.end_frame), (20, 80));

    let doc = shot.document().expect("a document");
    let own = crate::api::grade_track::own_pixels(&doc, comp.id, shot.layer_id, None, (64.0, 64.0));
    let still = own.comp(comp.id).expect("comp");
    assert_eq!(
        lumit_core::group::retime::shown_frame(still, shot.layer_id, 30),
        30,
        "a window track draws the frame it is on"
    );
}

#[test]
fn what_is_dropped_into_a_slowed_group_starts_where_it_was_dropped() {
    use crate::api::place::BridgeLayerPlacement;
    let project = LumitBridgeState::new_project(None).expect("a new project");
    let inner = project.new_composition("Inner".into(), None).expect("comp");
    let comp = project.new_composition("Scene".into(), None).expect("comp");
    let below = comp.add_solid_layer(None).expect("solid");
    let above = comp.add_solid_layer(None).expect("solid");
    let ids = vec![above.layer_id, below.layer_id];
    let group = comp.group_layers(ids, "Slow".into()).expect("grouped");
    above
        .commit(Op::SetGroupRetime {
            comp: comp.id,
            group,
            retime: Some(keyed(SideInterp::Linear, [(0, 0.0), (10, 5.0)])),
        })
        .expect("slowed");
    let rate = comp.composition().expect("comp").frame_rate;
    let frame = rate.frame_at(lumit_core::time::CompTime(second_at(4)));
    for (row, start) in [(1, 2.0), (0, 4.0)] {
        let placed = comp
            .place_items(
                vec![ItemReference::Composition(inner.clone())],
                BridgeLayerPlacement {
                    row: Some(row),
                    start_frame: Some(frame),
                    position: None,
                    arrival: None,
                    light_names: None,
                    end_to_end: false,
                    audio_only: false,
                    source_drags: None,
                },
            )
            .expect("placed");
        let layer = placed[0].item().expect("layer");
        assert!(
            (layer.start_offset.0.to_f64() - start).abs() < 1e-6,
            "{row}"
        );
        project.undo().expect("undone");
    }
}
