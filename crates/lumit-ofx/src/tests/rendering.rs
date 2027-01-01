use super::*;

/// **The clips are bound before the first question, not before the render.**
///
/// A plugin asks its input how big it is inside
/// `getRegionOfDefinition` — most of openfx-misc does — and a host that binds
/// its clips in time for `kOfxImageEffectActionRender` and no earlier answers
/// "there is no image" to all of that. The plugin then fails the action, and the
/// whole render fails for a reason that has nothing to do with pixels. The
/// conformance bench is what found it; this is the small version.
#[test]
fn a_clip_can_be_measured_before_the_render_action() {
    let _ledger = image_ledger();
    let Some((_root, bundle, report)) = a_described_bundle("a_clip_can_be_measured") else {
        return;
    };
    let Some(probe) = a_probe(&bundle) else {
        skipped("a_clip_can_be_measured_before_the_render_action");
        return;
    };
    probe_call(&probe, b"LumitTestPlugResetProbes\0");
    assert_eq!(
        probe_call(&probe, b"LumitTestPlugRodSawSource\0"),
        0,
        "nothing has asked yet"
    );

    let rendered = render_once(
        &bundle,
        &report,
        "com.lumitlab.testplug",
        &RenderRequest::filter(0.0, a_test_frame(6, 4)),
        &ParamSnapshot::new(),
    );
    assert!(
        rendered.is_ok(),
        "the render itself worked ({:?})",
        rendered.err()
    );
    assert_eq!(
        probe_call(&probe, b"LumitTestPlugRodSawSource\0"),
        1,
        "the plugin asked its Source clip how big it was during          getRegionOfDefinition, and the host could say"
    );
    assert_eq!(crate::suites::memory::image_bytes_live(), 0);
}

/// **An instance carries the project it is part of**, and a plugin reads all of
/// it while it is being constructed: the project's size and extent, how long the
/// effect runs, whether tiles are on. A plugin that cannot find one of them
/// throws before it exists — six of the conformance bench's plugins died on
/// `ProjectExtent` alone, and none of them had done anything wrong.
///
/// The size is the frame being rendered, not a standing default, because a
/// generator places itself by it.
#[test]
fn an_instance_knows_how_big_the_project_is_and_the_render_keeps_it_true() {
    let _ledger = image_ledger();
    let Some((_root, bundle, report)) = a_described_bundle("an_instance_knows_how_big") else {
        return;
    };
    let plugin = plugin_of(&bundle, "com.lumitlab.testplug.passthrough");
    let descriptor = &described(&report, "com.lumitlab.testplug.passthrough").descriptor;
    let instance = Instance::create(plugin, descriptor, Context::Filter, &ParamSnapshot::new())
        .expect("an instance");

    let props_of = |handle: Handle| -> PropertySet {
        let state = state();
        let props = state.effects.get(handle).expect("the instance").props;
        state.props.get(props).expect("its property set").clone()
    };

    let born = props_of(instance.handle());
    assert_eq!(born.get_double(keys::PROJECT_SIZE, 0), Ok(1920.0));
    assert_eq!(born.get_double(keys::PROJECT_EXTENT, 1), Ok(1080.0));
    assert_eq!(born.get_double(keys::EFFECT_DURATION, 0), Ok(1.0));
    assert_eq!(born.get_int(keys::SUPPORTS_TILES, 0), Ok(0));

    let token = Epoch::new().token();
    let request = RenderRequest::filter(0.0, a_test_frame(9, 4));
    crate::render::render(plugin, &instance, &request, &token).expect("it rendered");
    let after = props_of(instance.handle());
    assert_eq!(after.get_double(keys::PROJECT_SIZE, 0), Ok(9.0));
    assert_eq!(after.get_double(keys::PROJECT_SIZE, 1), Ok(4.0));
    assert_eq!(after.get_double(keys::PROJECT_EXTENT, 0), Ok(9.0));

    instance.destroy(plugin).expect("destroyed");
}

/// **The clip is as long as the frames in hand, and the plugin is told so.**
/// A plugin that reads the frames either side clamps what it asks for to its
/// clip's frame range, so a range that stops at the frame in hand is a plugin
/// that never asks for a second frame. The neighbours a request carries widen
/// the range before the plugin's first question, and come off with the
/// pictures afterwards. A second input the request has no picture for is
/// unconnected, so a plugin with an optional one does not fetch from it.
#[test]
fn a_render_with_neighbours_tells_the_plugin_how_long_its_clip_is() {
    let _ledger = image_ledger();
    let Some((_root, bundle, report)) = a_described_bundle("a_render_with_neighbours") else {
        return;
    };
    let plugin = plugin_of(&bundle, "com.lumitlab.testplug.passthrough");
    let mut descriptor = described(&report, "com.lumitlab.testplug.passthrough")
        .descriptor
        .clone();
    descriptor.clips.push(crate::describe::ClipDescription {
        name: "Vectors".to_owned(),
        props: PropertySet::new(),
    });
    let instance = Instance::create(plugin, &descriptor, Context::Filter, &ParamSnapshot::new())
        .expect("an instance");

    let clip_props = |handle: Handle, name: &str| -> PropertySet {
        let state = state();
        let clip = state
            .effects
            .get(handle)
            .expect("the instance")
            .clips
            .iter()
            .find(|clip| clip.name == name)
            .expect("the clip")
            .props;
        state.props.get(clip).expect("its property set").clone()
    };
    let source_clip = |handle: Handle| clip_props(handle, crate::render::SOURCE_CLIP);
    assert_eq!(
        clip_props(instance.handle(), "Vectors").get_int(keys::CLIP_CONNECTED, 0),
        Ok(0),
        "an input this host never feeds is born unconnected"
    );
    let duration = |handle: Handle| -> f64 {
        let state = state();
        let props = state.effects.get(handle).expect("the instance").props;
        state
            .props
            .get(props)
            .expect("its property set")
            .get_double(keys::EFFECT_DURATION, 0)
            .expect("a duration")
    };

    let token = Epoch::new().token();
    let mut request = RenderRequest::filter(20.0, a_test_frame(9, 4));
    request.neighbours = vec![(-2, a_test_frame(9, 4)), (1, a_test_frame(9, 4))];
    assert_eq!(request.frame_span(), (18.0, 21.0));
    crate::render::render(plugin, &instance, &request, &token).expect("it rendered");

    let after = source_clip(instance.handle());
    assert_eq!(after.get_double(keys::FRAME_RANGE, 0), Ok(18.0));
    assert_eq!(after.get_double(keys::FRAME_RANGE, 1), Ok(21.0));
    assert_eq!(
        after.get_double(keys::CLIP_UNMAPPED_FRAME_RANGE, 0),
        Ok(18.0)
    );
    assert_eq!(
        after.get_double(keys::CLIP_UNMAPPED_FRAME_RANGE, 1),
        Ok(21.0)
    );
    assert_eq!(after.get_int(keys::CLIP_CONNECTED, 0), Ok(1));
    assert_eq!(duration(instance.handle()), 4.0);
    let vectors = clip_props(instance.handle(), "Vectors");
    assert_eq!(vectors.get_int(keys::CLIP_CONNECTED, 0), Ok(0));
    assert_eq!(vectors.get_double(keys::FRAME_RANGE, 1), Ok(21.0));

    let plain = RenderRequest::filter(30.0, a_test_frame(9, 4));
    crate::render::render(plugin, &instance, &plain, &token).expect("it rendered");
    let after = source_clip(instance.handle());
    assert_eq!(after.get_double(keys::FRAME_RANGE, 0), Ok(30.0));
    assert_eq!(after.get_double(keys::FRAME_RANGE, 1), Ok(30.0));
    assert_eq!(duration(instance.handle()), 1.0);

    instance.destroy(plugin).expect("destroyed");
}

/// **A plugin writes its own controls, and the host must let it.** The OFX
/// support library every commercial vendor is built on settles a plugin's
/// parameters with `paramSetValue` while `kOfxActionCreateInstance` is still
/// running; a host that answers `kOfxStatErrUnsupported` there has the library
/// throw, the action fail, and the instance never exist. From a layer that is
/// every plugin refusing to apply, each with a different status — whichever one
/// the vendor's own handler turned the exception into (docs/impl/ofx-host.md
/// §5).
///
/// So the write is accepted, into the instance's snapshot, and reads back.
/// **Every call here is a real C-variadic call** through the suite's own
/// function pointers (an `int`, a `double`, two doubles, a `const char *`),
/// so this one test proves the C shim (`suites/variadic.c`) pulls the right
/// number of the right kind on whichever platform the suite is running on,
/// including the one whose ABI puts variadic arguments somewhere else.
#[test]
fn a_plugin_writes_its_own_control_while_it_is_being_built() {
    let _ledger = image_ledger();
    let Some((_root, bundle, report)) = a_described_bundle("a_plugin_writes_its_own") else {
        return;
    };
    let plugin = plugin_of(&bundle, "com.lumitlab.testplug");
    let descriptor = &described(&report, "com.lumitlab.testplug").descriptor;
    let instance = Instance::create(plugin, descriptor, Context::Filter, &ParamSnapshot::new())
        .expect("an instance");

    let params = &crate::suites::parameter::SUITE;
    let suite = &crate::suites::image_effect::SUITE;
    let mut param_set: *mut c_void = std::ptr::null_mut();

    let handle_of = |param_set: *mut c_void, name: &CStr| -> *mut c_void {
        let mut handle: *mut c_void = std::ptr::null_mut();
        let mut props: *mut c_void = std::ptr::null_mut();
        // SAFETY: a live param set and valid out-parameters.
        assert_eq!(
            unsafe {
                (params.param_get_handle)(param_set, name.as_ptr(), &raw mut handle, &raw mut props)
            },
            Status::Ok.code()
        );
        handle
    };

    // SAFETY: a live instance handle and valid out-parameters throughout.
    unsafe {
        assert_eq!(
            (suite.get_param_set)(instance.handle().as_ptr(), &raw mut param_set),
            Status::Ok.code()
        );

        let amount = handle_of(param_set, c"gain");
        assert_eq!(
            (params.param_set_value)(amount, 0.75_f64),
            Status::Ok.code()
        );
        let mut read = 0.0_f64;
        assert_eq!(
            (params.param_get_value)(amount, std::ptr::from_mut(&mut read).cast::<c_void>()),
            Status::Ok.code()
        );
        assert!(
            (read - 0.75).abs() < f64::EPSILON,
            "the double came back {read}"
        );
        // It reads the same at every time, so it has no keys. Twixtor fails
        // its render on any other answer.
        let mut keys: c_uint = 9;
        assert_eq!(
            (params.param_get_num_keys)(amount, &raw mut keys),
            Status::Ok.code()
        );
        assert_eq!(keys, 0);

        let count = handle_of(param_set, c"count");
        assert_eq!(
            (params.param_set_value)(count, c_int::from(7_i16)),
            Status::Ok.code()
        );
        let mut read: c_int = 0;
        assert_eq!(
            (params.param_get_value)(count, std::ptr::from_mut(&mut read).cast::<c_void>()),
            Status::Ok.code()
        );
        assert_eq!(read, 7);

        // Two doubles, which proves the second argument is pulled and not
        // assumed, and at a time, which proves the shim skips the named
        // argument before the list.
        let centre = handle_of(param_set, c"centre");
        assert_eq!(
            (params.param_set_value_at_time)(centre, 12.0, 3.0_f64, 4.0_f64),
            Status::Ok.code()
        );
        let (mut x, mut y) = (0.0_f64, 0.0_f64);
        assert_eq!(
            (params.param_get_value_at_time)(
                centre,
                12.0,
                std::ptr::from_mut(&mut x).cast::<c_void>(),
                std::ptr::from_mut(&mut y).cast::<c_void>(),
            ),
            Status::Ok.code()
        );
        assert_eq!((x, y), (3.0, 4.0));

        let mut moving = ParamSnapshot::new();
        moving.set("centre", PropValue::Double(vec![3.0, 4.0]));
        moving.motion = Some(
            serde_json::to_vec(&serde_json::json!({
                "frame":30.0,"local":0.5,"fps":60.0,"rows":{"centre":[{
                "index":0,"scale":1.0,"source":{"Curve":{"animation":{"Keyframed":[
                    {"time":[0,1],"value":0.0,"interp_in":"Linear","interp_out":"Linear"},
                    {"time":[1,1],"value":6.0,"interp_in":"Linear","interp_out":"Linear"}
                ]}}}
            }]}}))
            .unwrap()
            .into(),
        );
        instance.set_params(moving).unwrap();
        for (frame, expected) in [(29.5, 2.95), (30.0, 3.0), (30.25, 3.025)] {
            assert_eq!(
                (params.param_get_value_at_time)(
                    centre,
                    frame,
                    std::ptr::from_mut(&mut x).cast::<c_void>(),
                    std::ptr::from_mut(&mut y).cast::<c_void>()
                ),
                Status::Ok.code()
            );
            assert!((x - expected).abs() < 1e-10);
            assert_eq!(y, 4.0);
        }

        let mut slid = ParamSnapshot::new();
        slid.set("centre", PropValue::Double(vec![11.0, 4.0]));
        slid.motion_scale = 0.5;
        slid.motion = Some(
            serde_json::to_vec(&serde_json::json!({
                "frame":30.0,"local":0.5,"fps":60.0,"rows":{"centre":[{
                "index":0,"spatial":true,"source":{"Curve":{"animation":{"Keyframed":[
                    {"time":[0,1],"value":0.0,"interp_in":"Linear","interp_out":"Linear"},
                    {"time":[1,1],"value":6.0,"interp_in":"Linear","interp_out":"Linear"}
                ]}}}
            }]}}))
            .unwrap()
            .into(),
        );
        instance.set_params(slid).unwrap();
        assert_eq!(
            (params.param_get_value_at_time)(
                centre,
                29.5,
                std::ptr::from_mut(&mut x).cast::<c_void>(),
                std::ptr::from_mut(&mut y).cast::<c_void>()
            ),
            Status::Ok.code()
        );
        assert!((x - 10.975).abs() < 1e-10, "{x}");

        let mut back = ParamSnapshot::new();
        back.set("centre", PropValue::Double(vec![3.0, 4.0]));
        instance.set_params(back).unwrap();
        assert_eq!(
            (params.param_get_value_at_time)(
                centre,
                29.5,
                std::ptr::from_mut(&mut x).cast::<c_void>(),
                std::ptr::from_mut(&mut y).cast::<c_void>()
            ),
            Status::Ok.code()
        );
        assert_eq!((x, y), (3.0, 4.0));

        let label = handle_of(param_set, c"caption");
        let text = c"written";
        assert_eq!(
            (params.param_set_value)(label, text.as_ptr()),
            Status::Ok.code()
        );
        let mut read: *const c_char = std::ptr::null();
        assert_eq!(
            (params.param_get_value)(label, std::ptr::from_mut(&mut read).cast::<c_void>()),
            Status::Ok.code()
        );
        assert_eq!(CStr::from_ptr(read), c"written");

        let button = handle_of(param_set, c"trigger");
        assert_eq!(
            (params.param_set_value)(button),
            Status::ErrUnsupported.code()
        );
    }

    instance.destroy(plugin).expect("destroyed");
}

#[test]
fn a_negative_row_bytes_image_comes_back_the_right_way_up() {
    let _ledger = image_ledger();
    let Some((_root, bundle, report)) = a_described_bundle("a_negative_row_bytes_image") else {
        return;
    };
    let source = a_test_frame(6, 7);

    for order in [RowOrder::BottomUp, RowOrder::TopDown] {
        let mut request = RenderRequest::filter(0.0, source.clone());
        request.order = order;
        let rendered = render_once(
            &bundle,
            &report,
            "com.lumitlab.testplug.passthrough",
            &request,
            &ParamSnapshot::new(),
        )
        .expect("it rendered");
        assert_eq!(rendered.frame, source, "{order:?} came back wrong");
    }

    let image = Image::from_frame(&source, RowOrder::TopDown).expect("an image");
    assert!(image.row_bytes() < 0, "top-down means negative row bytes");
}

/// What the host actually hands a plugin is the bottom-up layout, with
/// **positive** row bytes. Both layouts are legal and the test above proves
/// both work through a plugin that honours the sign; this one pins that the
/// negative sign is never sent, because a shipped plugin gets it wrong.
/// ntsc-rs 0.9.4 computes its first-row offset for a negative stride in pixel
/// units and applies it in bytes, so a top-down fp32 frame has it write three
/// quarters of a frame past the end of the block: a heap corruption in the
/// broker, and a mostly transparent picture in the viewer with no error to
/// show for it.
#[test]
fn a_filter_request_hands_the_plugin_positive_row_bytes() {
    let _ledger = image_ledger();
    let source = a_test_frame(6, 7);
    let request = RenderRequest::filter(0.0, source.clone());
    assert_eq!(request.order, RowOrder::BottomUp);
    let image = Image::from_frame(&source, request.order).expect("an image");
    assert!(
        image.row_bytes() > 0,
        "the layout a plugin is handed has positive row bytes"
    );
}

#[test]
fn the_action_order_is_the_one_the_note_lists() {
    let _ledger = image_ledger();
    let Some((_root, bundle, report)) = a_described_bundle("the_action_order") else {
        return;
    };
    let Some(probe) = a_probe(&bundle) else {
        skipped("the_action_order_is_the_one_the_note_lists");
        return;
    };
    probe_call(&probe, b"LumitTestPlugResetProbes\0");

    let _ = render_once(
        &bundle,
        &report,
        "com.lumitlab.testplug.passthrough",
        &RenderRequest::filter(0.0, a_test_frame(4, 4)),
        &ParamSnapshot::new(),
    )
    .expect("it rendered");

    let seen = action_log(&probe);
    let mut expected = vec![actions::CREATE_INSTANCE.to_owned()];
    expected.extend(
        crate::render::RENDER_ACTIONS
            .iter()
            .map(|action| (*action).to_owned()),
    );
    expected.push(actions::DESTROY_INSTANCE.to_owned());
    assert_eq!(seen, expected);
}

/// Two instances of a fully safe plugin overlap; two of an unsafe one cannot.
///
/// The plugin holds each render at a rendezvous until two are in flight, or
/// until its own deadline — so "did they overlap?" has a definite answer rather
/// than a race with a sleep in it.
#[test]
fn concurrent_renders_follow_the_plugins_own_declaration() {
    let _ledger = image_ledger();
    let Some((_root, bundle, report)) = a_described_bundle("concurrent_renders") else {
        return;
    };
    let Some(probe) = a_probe(&bundle) else {
        skipped("concurrent_renders_follow_the_plugins_own_declaration");
        return;
    };

    struct Shared(*const crate::bundle::PluginRef);
    // SAFETY: the pointer is into the bundle's plugin list, which outlives the
    // scope that reads it; nothing mutates the `PluginRef`; and calling the
    // plugin's own entry from two threads is exactly what its declared thread
    // safety is a statement about — which the host obeys, so the unsafe plugin
    // is never actually re-entered.
    unsafe impl Sync for Shared {}

    for (identifier, expected, safety) in [
        (
            "com.lumitlab.testplug.passthrough",
            2,
            ThreadSafety::FullySafe,
        ),
        ("com.lumitlab.testplug.unsafe", 1, ThreadSafety::Unsafe),
    ] {
        let plugin = plugin_of(&bundle, identifier);
        let descriptor = &described(&report, identifier).descriptor;
        let instances: Vec<Instance> = (0..2)
            .map(|_| {
                Instance::create(plugin, descriptor, Context::Filter, &ParamSnapshot::new())
                    .expect("an instance")
            })
            .collect();
        assert_eq!(instances[0].thread_safety(), safety, "{identifier}");

        probe_call(&probe, b"LumitTestPlugResetProbes\0");
        probe_set(&probe, b"LumitTestPlugSetRenderRendezvous\0", 2);

        let shared = Shared(std::ptr::from_ref(plugin));
        std::thread::scope(|scope| {
            for instance in &instances {
                let shared = &shared;
                scope.spawn(move || {
                    // SAFETY: as the `unsafe impl` above.
                    let plugin = unsafe { &*shared.0 };
                    let token = Epoch::new().token();
                    let request = RenderRequest::filter(0.0, a_test_frame(4, 4));
                    let _ = crate::render::render(plugin, instance, &request, &token);
                });
            }
        });

        let seen = probe_call(&probe, b"LumitTestPlugMaxConcurrentRenders\0");
        assert_eq!(seen, expected, "{identifier} ran {seen} renders at once");
        probe_set(&probe, b"LumitTestPlugSetRenderRendezvous\0", 0);

        for instance in instances {
            instance.destroy(plugin).expect("destroyed");
        }
    }
}

#[test]
fn a_failed_render_is_an_error_and_not_a_half_written_frame() {
    let _ledger = image_ledger();
    let Some((_root, bundle, report)) = a_described_bundle("a_failed_render") else {
        return;
    };
    let Some(probe) = a_probe(&bundle) else {
        skipped("a_failed_render_is_an_error_and_not_a_half_written_frame");
        return;
    };
    probe_call(&probe, b"LumitTestPlugResetProbes\0");
    probe_set(&probe, b"LumitTestPlugSetRenderFails\0", 1);

    let outcome = render_once(
        &bundle,
        &report,
        "com.lumitlab.testplug.passthrough",
        &RenderRequest::filter(0.0, a_test_frame(4, 4)),
        &ParamSnapshot::new(),
    );
    probe_set(&probe, b"LumitTestPlugSetRenderFails\0", 0);

    assert_eq!(
        outcome.err(),
        Some(RenderError::Plugin {
            action: actions::RENDER,
            status: Status::Failed,
        })
    );
    let seen = action_log(&probe);
    assert!(seen.iter().any(|had| had == actions::END_SEQUENCE_RENDER));
    assert_eq!(crate::suites::memory::image_bytes_live(), 0);
}

#[test]
fn a_stale_epoch_stops_the_render_before_the_plugin_is_asked() {
    let _ledger = image_ledger();
    let Some((_root, bundle, report)) = a_described_bundle("a_stale_epoch") else {
        return;
    };
    let Some(probe) = a_probe(&bundle) else {
        skipped("a_stale_epoch_stops_the_render_before_the_plugin_is_asked");
        return;
    };

    let identifier = "com.lumitlab.testplug.passthrough";
    let plugin = plugin_of(&bundle, identifier);
    let instance = Instance::create(
        plugin,
        &described(&report, identifier).descriptor,
        Context::Filter,
        &ParamSnapshot::new(),
    )
    .expect("an instance");

    probe_call(&probe, b"LumitTestPlugResetProbes\0");
    let epoch = Epoch::new();
    let token = epoch.token();
    epoch.bump();

    let request = RenderRequest::filter(0.0, a_test_frame(4, 4));
    let outcome = crate::render::render(plugin, &instance, &request, &token);
    instance.destroy(plugin).expect("destroyed");

    assert_eq!(outcome.err(), Some(RenderError::Cancelled));
    let seen = action_log(&probe);
    assert!(
        seen.iter()
            .all(|action| action == actions::DESTROY_INSTANCE),
        "the plugin was asked something: {seen:?}"
    );
}

#[test]
fn releasing_an_image_twice_is_a_status() {
    let _ledger = image_ledger();
    let Some((_root, bundle, report)) = a_described_bundle("releasing_an_image_twice") else {
        return;
    };
    let identifier = "com.lumitlab.testplug.passthrough";
    let plugin = plugin_of(&bundle, identifier);
    let instance = Instance::create(
        plugin,
        &described(&report, identifier).descriptor,
        Context::Filter,
        &ParamSnapshot::new(),
    )
    .expect("an instance");

    let mut images = std::collections::BTreeMap::new();
    images.insert(
        "Source".to_owned(),
        Image::from_frame(&a_test_frame(4, 4), RowOrder::TopDown).expect("an image"),
    );
    drop(
        crate::instance::set_images(instance.handle(), images, std::collections::BTreeMap::new())
            .expect("set"),
    );

    let suite = &crate::suites::image_effect::SUITE;
    let mut clip: *mut c_void = std::ptr::null_mut();
    let mut props: *mut c_void = std::ptr::null_mut();
    let mut image: *mut c_void = std::ptr::null_mut();
    // SAFETY: valid out-parameters, and handles the host itself minted.
    unsafe {
        assert_eq!(
            (suite.clip_get_handle)(
                instance.handle().as_ptr(),
                c"Source".as_ptr(),
                &raw mut clip,
                &raw mut props,
            ),
            Status::Ok.code()
        );
        assert!(!clip.is_null(), "an instance's clip has a handle");
        assert_eq!(
            (suite.clip_get_image)(clip, 0.0, std::ptr::null(), &raw mut image),
            Status::Ok.code()
        );
        assert_eq!((suite.clip_release_image)(image), Status::Ok.code());
        assert_eq!(
            (suite.clip_release_image)(image),
            Status::ErrBadHandle.code(),
            "the second release must be a status, not a second free"
        );
    }

    drop(crate::instance::take_images(instance.handle()).expect("taken"));
    instance.destroy(plugin).expect("destroyed");
    assert_eq!(crate::suites::memory::image_bytes_live(), 0);
}

#[test]
fn the_thread_suite_counts_honestly_and_indexes_correctly() {
    let Some((_root, bundle)) = a_loaded_bundle("the_thread_suite_counts_honestly") else {
        return;
    };
    let Some(probe) = a_probe(&bundle) else {
        skipped("the_thread_suite_counts_honestly_and_indexes_correctly");
        return;
    };
    // SAFETY: the export is declared in the test plugin with this signature.
    let symbol: Result<libloading::Symbol<unsafe extern "C" fn(*mut c_int) -> c_int>, _> =
        unsafe { probe.get(b"LumitTestPlugFanOut\0") };
    let Ok(fan_out) = symbol else {
        skipped("the_thread_suite_counts_honestly_and_indexes_correctly");
        return;
    };

    let mut cpus: c_int = 0;
    // SAFETY: a valid out-parameter.
    let distinct = unsafe { fan_out(&raw mut cpus) };
    let expected = crate::suites::multi_thread::host_thread_count();
    assert_eq!(
        usize::try_from(cpus),
        Ok(expected),
        "the count must be what the host really spends"
    );
    assert_eq!(
        usize::try_from(distinct),
        Ok(expected),
        "every thread must be told a different index"
    );
}
