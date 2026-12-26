use super::*;

const STRAIGHT: BridgeCutMove = BridgeCutMove {
    overlap: false,
    ripple: false,
    nudge_ticks: 0,
    transition: None,
};

#[test]
fn a_clip_past_a_fixed_compositions_end_lengthens_it() {
    let (project, comp, top, length) = cut_row(2);
    let mut settings = comp.get_settings().expect("settings");
    settings.duration = BridgeRational { num: 4, den: 1 };
    comp.set_settings(settings, None).expect("fixed");
    let made = || comp.composition().expect("comp");
    assert!(!made().automatic_duration());
    let four = made().duration;
    let ids: Vec<Uuid> = row_clips(&top).iter().map(|c| c.id).collect();
    let moved = comp.cut_move(vec![ids[1]], ids[1], 30, None, false, STRAIGHT);
    assert_eq!(moved.expect("answered"), BridgeCutResult::Done);
    let end = made().frame_rate.time_of_frame(2 * length + 30);
    assert_eq!(made().duration.0, end.expect("a time").0);
    project.undo().expect("undone");
    assert_eq!(made().duration, four);
    assert_eq!(row_frames(&top)[1], (length, 2 * length));
}

#[test]
#[cfg(feature = "media")]
fn a_placed_clip_spares_unrelated_sound_on_the_paired_track() {
    let dir = tempfile::tempdir().expect("temp dir");
    let Some((project, comp, footage)) = two_stream_recording(dir.path()) else {
        return;
    };
    let span = |num| BridgeRational { num, den: 1 };
    let place = |target, at| {
        let done = comp.cut_place(target, &footage, span(0), span(1), at, false, true, None);
        assert_eq!(done.expect("placed"), BridgeCutResult::Done);
    };
    place(None, 0);
    let rows = comp.get_layers().expect("layers");
    let (top, below) = (rows[0].clone(), rows[1].clone());
    let second = row_frames(&top)[0].1;
    let mut heard = row_clips(&below);
    let mut other = heard[0].clone();
    other.id = Uuid::now_v7();
    other.link = None;
    let rate = comp.composition().expect("comp").frame_rate;
    other.place_start = rate.time_of_frame(2 * second).expect("a time").0;
    heard.push(other.clone());
    put(&below, heard);

    place(Some(top.clone()), 2 * second);
    assert_eq!(row_frames(&top)[1], (2 * second, 3 * second));
    assert_eq!(row_clips(&below)[1], other);
    assert_eq!(comp.get_layers().expect("layers").len(), 3);

    project.undo().expect("undo");
    let group = comp
        .group_layers(vec![top.id()], "Slow".into())
        .expect("grouped");
    let curve = group_clock_tests::keyed(lumit_core::anim::SideInterp::Linear, [(0, 0.), (10, 5.)]);
    top.commit(Op::SetGroupRetime {
        comp: comp.id(),
        group,
        retime: Some(curve),
    })
    .expect("slowed");
    let before = row_clips(&below);
    place(Some(top.clone()), 2 * second);
    assert_eq!(row_frames(&top)[1], (second, 2 * second));
    assert_eq!(row_clips(&below), before);
    assert_eq!(comp.get_layers().expect("layers").len(), 3);
    project.undo().expect("undo");
    assert_eq!(row_clips(&below), before);
    assert_eq!(comp.get_layers().expect("layers").len(), 2);
}
