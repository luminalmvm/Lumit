use super::*;

#[test]
fn composition_settings_round_trip_including_a_drop_frame_rate() {
    let (project, ..) = project_with_folder();
    let comp = add_comp(&project, "Scene");

    let before = comp.get_settings().expect("settings");
    assert_eq!((before.fps_num, before.fps_den), (30, 1));
    let layer = comp.add_solid_layer(None).expect("layer");
    let place = |l: &LayerReference| {
        let t = l.item().expect("layer").transform;
        (t.position_x.value_at(0.0), t.position_y.value_at(0.0))
    };
    let was = place(&layer);

    comp.set_settings(
        BridgeCompSettings {
            name: "Renamed".into(),
            width: 1280,
            height: 720,
            fps_num: 30000,
            fps_den: 1001,
            duration: BridgeRational { num: 8, den: 1 },
            background: [0.0, 0.0, 0.0, 1.0],
            shutter_angle: 180.0,
            motion_blur_samples: 16,
            motion_blur_limit: 128,
        },
        None,
    )
    .expect("applied");

    let after = comp.get_settings().expect("settings");
    assert_eq!(after.name, "Renamed");
    assert_eq!((after.width, after.height), (1280, 720));
    assert_eq!(
        (after.fps_num, after.fps_den),
        (30000, 1001),
        "the exact rate survives — no float round trip"
    );
    assert_eq!(
        (after.duration.num, after.duration.den),
        (8, 1),
        "the length is the exact seconds it was given"
    );
    assert_eq!(comp.duration_frames().expect("frames"), 239, "8 s at 29.97");
    let now = place(&layer);
    assert_eq!(
        (now.0 - was.0, now.1 - was.1),
        (
            (1280.0 - f64::from(before.width)) / 2.0,
            (720.0 - f64::from(before.height)) / 2.0
        ),
        "a new size keeps the picture centred"
    );
    project.undo().expect("undo");
    assert_eq!(
        place(&layer),
        was,
        "and one step takes the size and the move back"
    );
}

#[test]
fn changing_only_the_frame_rate_leaves_the_comp_and_its_layers_where_they_were() {
    let (project, ..) = project_with_folder();
    let comp = add_comp(&project, "Scene");
    let layer = comp.add_solid_layer(None).expect("layer");
    let span_before = layer.get_span().expect("span");

    let before = comp.get_settings().expect("settings");
    assert_eq!(comp.duration_frames().expect("frames"), 300, "10 s at 30");

    comp.set_settings(
        BridgeCompSettings {
            fps_num: 60,
            ..before
        },
        None,
    )
    .expect("applied");

    let after = comp.get_settings().expect("settings");
    assert_eq!(
        (after.duration.num, after.duration.den),
        (10, 1),
        "still ten seconds long"
    );
    assert_eq!(
        comp.duration_frames().expect("frames"),
        600,
        "the same ten seconds, counted twice as finely"
    );
    assert_eq!(
        layer.get_span().expect("span"),
        span_before,
        "the layer occupies the same time — the rate is not a speed control"
    );
}
