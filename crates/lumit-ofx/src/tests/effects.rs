use super::*;

#[test]
fn a_plugin_registers_and_is_found_by_the_catalogue() {
    let Some(schema) = a_registered_plugin(
        "a_plugin_registers_and_is_found",
        "com.lumitlab.testplug",
        2,
    ) else {
        return;
    };
    assert_eq!(schema.match_name, "ofx:com.lumitlab.testplug");

    let found = lumit_core::fx::catalogue::BUILTIN_DEFS
        .get("ofx:com.lumitlab.testplug")
        .expect("the catalogue answers to the plugin");
    assert!(std::ptr::eq(found.schema(), schema));
    assert_eq!(
        lumit_core::fx::builtins::schema("ofx:com.lumitlab.testplug").map(|s| s.label),
        Some(schema.label)
    );

    let inst = lumit_core::fx::builtins::instantiate("ofx:com.lumitlab.testplug")
        .expect("the catalogue instantiates it");
    assert_eq!(
        inst.effect.namespace,
        lumit_core::model::EffectNamespace::Ofx
    );
    assert_eq!(inst.effect.match_name, "ofx:com.lumitlab.testplug");
    assert!(inst.params.iter().any(|p| p.id == "gain"));

    let order: Vec<&str> = lumit_core::fx::catalogue::BUILTIN_DEFS
        .iter()
        .map(|d| d.schema().match_name)
        .collect();
    let builtins: Vec<&str> = lumit_core::fx::catalogue::BUILTINS
        .iter()
        .map(|s| s.match_name)
        .collect();
    assert_eq!(&order[..builtins.len()], &builtins[..]);
    assert!(order.contains(&"ofx:com.lumitlab.testplug"));
}

#[test]
fn a_plugin_definition_renders_from_the_resolved_bag() {
    let _ledger = image_ledger();
    let Some(_) = a_registered_plugin("a_plugin_definition_renders", "com.lumitlab.testplug", 2)
    else {
        return;
    };
    let def = lumit_core::fx::catalogue::BUILTIN_DEFS
        .get("ofx:com.lumitlab.testplug")
        .expect("registered");

    let mut inst =
        lumit_core::fx::builtins::instantiate("ofx:com.lumitlab.testplug").expect("instantiated");
    for param in &mut inst.params {
        if param.id == "gain" {
            param.value = EffectValue::Float(lumit_core::anim::Property::fixed(2.0));
        }
    }
    let stack = lumit_core::fx::resolved::resolve_stack(
        std::slice::from_ref(&inst),
        0.0,
        1000.0,
        1.0,
        &lumit_core::fx::markers::MarkerContext::NONE,
        std::sync::Arc::new(lumit_core::expression::ExpressionContext::detached()),
    );
    let op = stack.get(0).expect("the plugin resolved to an op");
    assert_eq!(
        op.params.get(lumit_core::fx::params::ParamId::new("gain")),
        Some(Value::Float(2.0))
    );

    let mut rgba: Vec<f32> = (0..4 * 4 * 4).map(|i| (i as f32) / 64.0).collect();
    let before = rgba.clone();
    def.apply_cpu_at(inst.id, 0.0, &mut rgba, 4, 4, op.params);
    assert_eq!(def.last_error(), None, "the plugin rendered");
    for (out, was) in rgba.iter().zip(&before) {
        assert!(
            (*out - was * 2.0).abs() < 0.01,
            "expected {} doubled, got {out}",
            was
        );
    }
}

#[test]
fn a_disabled_plugin_renders_identity_byte_for_byte() {
    let schema: &'static EffectSchema = Box::leak(Box::new(EffectSchema {
        match_name: "ofx:test.disabled",
        label: "Disabled test plugin",
        version: 1,
        category: lumit_core::fx::schema::FxCategory::Utility,
        traits: lumit_core::fx::schema::EffectTraits {
            cost: lumit_core::fx::schema::CostClass::Heavy,
            roi: lumit_core::fx::schema::Roi::FullFrame,
            temporal: &[0],
            premultiplied: true,
            seeded: false,
            beat_input: false,
        },
        params: &[],
        groups: &[],
        enabled_when: &[],
        matte: lumit_core::fx::schema::MatteRole::None,
    }));
    let descriptor = PluginDescriptor {
        identifier: "test.disabled".to_owned(),
        version: (1, 0),
        grouping: String::new(),
        label: "Disabled test plugin".to_owned(),
        contexts: vec![Context::Filter],
        params: Vec::new(),
        clips: Vec::new(),
        temporal: false,
        render_thread_safety: None,
    };
    let def = OfxEffectDef::new(&descriptor, schema, std::sync::Arc::new(DeadHost));

    // Values chosen so that a trip through the fp16 boundary would change them:
    // an identity that rounds is not an identity.
    let before: Vec<f32> = vec![
        0.100_000_1,
        1.000_000_1,
        2.500_003,
        0.999_999_9,
        -0.25,
        3.7,
        0.0,
        1.0,
        0.333_333_34,
        0.666_666_7,
        12.345_678,
        0.5,
    ];
    let mut rgba = before.clone();
    def.apply_cpu(&mut rgba, 3, 1, Params::EMPTY);
    assert_eq!(rgba, before, "a disabled plugin changed the picture");
    assert_eq!(
        def.last_error().as_deref(),
        Some("the plugin is disabled for this session"),
        "the failure is reported for the badge"
    );
    assert_eq!(def.last_error(), None);
}

#[test]
fn a_pressed_button_brings_back_what_the_plugin_wrote() {
    let _ledger = image_ledger();
    let Some(schema) =
        a_registered_plugin("a_pressed_button_brings_back", "com.lumitlab.testplug", 1)
    else {
        return;
    };
    let def = lumit_core::fx::catalogue::BUILTIN_DEFS
        .get(schema.match_name)
        .expect("registered");
    let inst = lumit_core::fx::builtins::instantiate(schema.match_name).expect("instantiated");
    let rgba = vec![255u8; 4 * 4 * 4];
    let source = lumit_core::fx::registry::PressFrame {
        rgba: &rgba,
        width: 4,
        height: 4,
    };

    let pressed = def
        .press(&inst, 0.0, "trigger", &source)
        .expect("the press went through");
    assert_eq!(
        pressed.rows,
        vec![(
            "gain",
            Value::Float(lumit_ofx_testplug::TRIGGERED_GAIN as f32)
        )],
        "the one row the plugin changed, and only that one"
    );
    let memory = pressed
        .memory
        .expect("the blob has no row, so it is memory");
    let memory: ParamSnapshot = bincode::deserialize(&memory).expect("a snapshot");
    assert_eq!(
        memory.get("vendorBlob"),
        Some(&PropValue::String(vec![
            lumit_ofx_testplug::TRIGGERED_BLOB.to_owned()
        ])),
        "the blob came back as memory"
    );
    assert_eq!(memory.get("gain"), None, "a row is never also memory");

    assert!(def.press(&inst, 0.0, "nothing", &source).is_err());
}

#[test]
fn a_plugins_memory_reaches_its_render() {
    struct Recording(std::sync::Mutex<Option<ParamSnapshot>>);

    impl PluginHost for Recording {
        fn render(
            &self,
            _instance: uuid::Uuid,
            _time: f64,
            params: &ParamSnapshot,
            source: Frame16,
            _neighbours: &[(i32, Frame16)],
        ) -> Rendering {
            *self.0.lock().expect("the record") = Some(params.clone());
            Rendering {
                frame: source,
                error: None,
            }
        }

        fn frames_needed(
            &self,
            _instance: uuid::Uuid,
            _time: f64,
            _params: &ParamSnapshot,
        ) -> Option<Vec<i32>> {
            None
        }

        fn press(
            &self,
            _instance: uuid::Uuid,
            _time: f64,
            _params: &ParamSnapshot,
            _name: &str,
            _source: Frame16,
        ) -> Result<crate::instance::Settled, String> {
            Err("not this test".to_owned())
        }
    }

    let descriptor = PluginDescriptor {
        identifier: "test.memory".to_owned(),
        version: (1, 0),
        grouping: String::new(),
        label: "Memory test plugin".to_owned(),
        contexts: vec![Context::Filter],
        params: vec![crate::describe::ParamDescription {
            name: "vendorBlob".to_owned(),
            param_type: crate::ffi::param_types::CUSTOM.to_owned(),
            props: PropertySet::new(),
        }],
        clips: Vec::new(),
        temporal: false,
        render_thread_safety: None,
    };
    let schema: &'static EffectSchema = Box::leak(Box::new(
        crate::schema::schema_of(&descriptor).expect("a schema"),
    ));
    let host = std::sync::Arc::new(Recording(std::sync::Mutex::new(None)));
    let def = OfxEffectDef::new(&descriptor, schema, host.clone());
    let recorded = || {
        host.0
            .lock()
            .expect("the record")
            .clone()
            .expect("a render happened")
    };

    let mut inst = lumit_core::model::EffectInstance {
        id: uuid::Uuid::now_v7(),
        effect: lumit_core::model::EffectKey {
            namespace: lumit_core::model::EffectNamespace::Ofx,
            match_name: schema.match_name.to_owned(),
            version: 1,
            extra: serde_json::Map::new(),
        },
        enabled: true,
        params: Vec::new(),
        sample_temporally: true,
        custom_name: None,
        linked_pairs: Vec::new(),
        plugin_state: None,
        roto: None,
        extra: serde_json::Map::new(),
    };
    let mut kept = ParamSnapshot::new();
    kept.set("vendorBlob", PropValue::string("kept").expect("a string"));
    inst.set_plugin_state(&bincode::serialize(&kept).expect("bytes"));

    let mut rgba = vec![0.5f32; 2 * 2 * 4];
    let resolve = |inst: &lumit_core::model::EffectInstance| {
        let cx = lumit_core::fx::registry::ResolveCx {
            inst,
            lt: 0.0,
            diag_px: 100.0,
            px_scale: 1.0,
            markers: &lumit_core::fx::markers::MarkerContext::NONE,
            context: std::sync::Arc::new(lumit_core::expression::ExpressionContext::detached()),
        };
        let mut pushed = Vec::new();
        def.resolve_derived(&cx, &mut |id, value| pushed.push((id, value)));
        pushed
    };

    def.apply_cpu_at(inst.id, 0.0, &mut rgba, 2, 2, Params::EMPTY);
    assert_eq!(recorded().get("vendorBlob"), None);

    let pushed = resolve(&inst);
    assert_eq!(
        pushed.len(),
        2,
        "the memory's hash and the render path ride in the bag: {pushed:?}"
    );
    assert_ne!(pushed[0].1, Value::Int(0));
    def.apply_cpu_at(inst.id, 0.0, &mut rgba, 2, 2, Params::EMPTY);
    assert_eq!(
        recorded().get("vendorBlob"),
        Some(&PropValue::string("kept").expect("a string")),
        "the render was handed the memory"
    );

    inst.plugin_state = None;
    assert_eq!(resolve(&inst)[0].1, Value::Int(0));
    def.apply_cpu_at(inst.id, 0.0, &mut rgba, 2, 2, Params::EMPTY);
    assert_eq!(recorded().get("vendorBlob"), None);

    // A state out of a file that claims far more than it holds, here one
    // name a million million bytes long, is read as no memory at all. It is
    // not given the room first.
    inst.set_plugin_state(&[1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0]);
    resolve(&inst);
    def.apply_cpu_at(inst.id, 0.0, &mut rgba, 2, 2, Params::EMPTY);
    assert_eq!(recorded().get("vendorBlob"), None);
}

/// **The plugin is told its frame, and handed the frames either side.** The
/// resolve walk speaks in seconds and OFX counts in frames, so the comp's rate
/// turns the layer time into the frame the bag carries. The neighbours the
/// pass read back go to the host by offset, beside the picture, with one of
/// another size left out.
#[test]
fn a_plugin_is_told_its_frame_and_handed_its_neighbours() {
    use lumit_core::expression::ExpressionContext;
    use lumit_core::fx::{markers::MarkerContext, registry::ResolveCx};
    use lumit_core::model::{Composition, Document, LinearColour, ProjectItem};
    use lumit_core::time::{Duration, FrameRate, Rational};

    type Seen = (f64, Vec<(i32, f32)>);
    struct Seeing(std::sync::Mutex<Option<Seen>>);

    impl PluginHost for Seeing {
        fn render(
            &self,
            _instance: uuid::Uuid,
            time: f64,
            _params: &ParamSnapshot,
            source: Frame16,
            neighbours: &[(i32, Frame16)],
        ) -> Rendering {
            let seen = neighbours
                .iter()
                .map(|(offset, frame)| (*offset, frame.pixel(0, 0)[0]))
                .collect();
            *self.0.lock().expect("the record") = Some((time, seen));
            Rendering {
                frame: source,
                error: None,
            }
        }

        fn frames_needed(
            &self,
            _instance: uuid::Uuid,
            _time: f64,
            _params: &ParamSnapshot,
        ) -> Option<Vec<i32>> {
            None
        }

        fn press(
            &self,
            _instance: uuid::Uuid,
            _time: f64,
            _params: &ParamSnapshot,
            _name: &str,
            _source: Frame16,
        ) -> Result<crate::instance::Settled, String> {
            Err("not this test".to_owned())
        }
    }

    let descriptor = PluginDescriptor {
        identifier: "test.frame".to_owned(),
        version: (1, 0),
        grouping: String::new(),
        label: "Frame test plugin".to_owned(),
        contexts: vec![Context::Filter],
        params: vec![crate::describe::ParamDescription {
            name: "gain".to_owned(),
            param_type: crate::ffi::param_types::DOUBLE.to_owned(),
            props: PropertySet::new(),
        }],
        clips: Vec::new(),
        temporal: true,
        render_thread_safety: None,
    };
    let schema: &'static EffectSchema = Box::leak(Box::new(
        crate::schema::schema_of(&descriptor).expect("a schema"),
    ));
    let host = std::sync::Arc::new(Seeing(std::sync::Mutex::new(None)));
    let def = OfxEffectDef::new(&descriptor, schema, host.clone());
    let seen = || {
        host.0
            .lock()
            .expect("the record")
            .clone()
            .expect("a render happened")
    };
    let inst = lumit_core::model::EffectInstance {
        id: uuid::Uuid::now_v7(),
        effect: lumit_core::model::EffectKey {
            namespace: lumit_core::model::EffectNamespace::Ofx,
            match_name: schema.match_name.to_owned(),
            version: 1,
            extra: serde_json::Map::new(),
        },
        enabled: true,
        params: vec![lumit_core::model::EffectParam::new(
            "gain",
            EffectValue::Float(lumit_core::anim::Property {
                animation: lumit_core::anim::Animation::Expression("time".to_owned()),
                extra: serde_json::Map::new(),
            }),
        )],
        sample_temporally: true,
        custom_name: None,
        linked_pairs: Vec::new(),
        plugin_state: None,
        roto: None,
        extra: serde_json::Map::new(),
    };

    let comp = Composition {
        graph: None,
        master_volume_db: 0.0,
        master_keys: None,
        master_automation: Default::default(),
        loudness_target: None,
        lighting: Default::default(),
        blending: Default::default(),
        sound_mix: false,
        groups: Vec::new(),
        beat_grid: None,
        id: uuid::Uuid::now_v7(),
        name: "c".into(),
        width: 16,
        height: 16,
        frame_rate: FrameRate::new(60, 1).expect("a rate"),
        duration: Duration(Rational::new(10, 1).expect("a length")),
        background: LinearColour([0.0, 0.0, 0.0, 1.0]),
        work_area: None,
        layers: Vec::new(),
        markers: Vec::new(),
        motion_blur: Default::default(),
        extra: serde_json::Map::new(),
    };
    let comp_id = comp.id;
    let mut document = Document::new();
    document.items.push(ProjectItem::Composition(comp.into()));
    let cx = ResolveCx {
        inst: &inst,
        lt: 0.5,
        diag_px: 100.0,
        px_scale: 1.0,
        markers: &MarkerContext::NONE,
        context: std::sync::Arc::new(ExpressionContext {
            document: std::sync::Arc::new(document),
            comp: Some(comp_id),
            layer: None,
            comp_time: 0.5,
            current_depth: 0,
            inputs: None,
        }),
    };
    let mut bag = Vec::new();
    def.resolve_derived(&cx, &mut |id, value| bag.push((id, value)));
    assert!(
        bag.contains(&(
            lumit_core::fx::params::ParamId::new("derived.quiet.gain"),
            Value::Bool(true)
        )),
        "a moving row is marked quiet in the bag: {bag:?}"
    );

    let mut rgba = vec![0.5_f32; 2 * 2 * 4];
    let previous = vec![0.25_f32; 2 * 2 * 4];
    let next = vec![0.75_f32; 2 * 2 * 4];
    let short = vec![1.0_f32; 4];
    def.apply_cpu_temporal(
        inst.id,
        0.5,
        &mut rgba,
        2,
        2,
        Params::new(&bag),
        &[(-1, &previous), (1, &next), (2, &short)],
    );
    let (time, neighbours) = seen();
    assert_eq!(time, 30.0, "half a second at sixty a second is frame 30");
    assert_eq!(
        neighbours.len(),
        2,
        "a neighbour of another size is left out: {neighbours:?}"
    );
    assert_eq!(neighbours[0].0, -1);
    assert!((neighbours[0].1 - 0.25).abs() < 1e-3);
    assert_eq!(neighbours[1].0, 1);
    assert!((neighbours[1].1 - 0.75).abs() < 1e-3);

    def.apply_cpu_at(inst.id, 7.0, &mut rgba, 2, 2, Params::EMPTY);
    let (time, neighbours) = seen();
    assert_eq!(time, 7.0);
    assert!(neighbours.is_empty());
}

/// The host keeps its brokers in a static, and a static is never dropped, so
/// a ring file only ever went away by luck. The maker's handle now carries
/// delete-on-close: the file must be gone once the process that made it has
/// ended, dropped or not. The probe is a child copy of this test binary that
/// makes a ring, forgets it, and exits.
#[cfg(windows)]
#[test]
fn a_forgotten_ring_goes_with_its_process() {
    const PROBE: &str = "LUMIT_OFX_RING_PROBE";
    if let Ok(path) = std::env::var(PROBE) {
        let ring = crate::ipc::shm::Ring::create(Path::new(&path), 8, 8).expect("a ring");
        std::mem::forget(ring);
        std::process::exit(0);
    }
    let path = std::env::temp_dir().join(format!("lumit-ofx-probe-{}.ring", std::process::id()));
    let status = std::process::Command::new(std::env::current_exe().expect("this test binary"))
        .args([
            "tests::effects::a_forgotten_ring_goes_with_its_process",
            "--exact",
            "--test-threads=1",
        ])
        .env(PROBE, &path)
        .status()
        .expect("the probe runs");
    assert!(status.success(), "the probe made its ring and exited");
    let leaked = path.exists();
    let _ = std::fs::remove_file(&path);
    assert!(
        !leaked,
        "the ring file outlived the process that made it: {}",
        path.display()
    );
}

/// A value the host changes reaches the plugin as `kOfxActionInstanceChanged`,
/// wrapped, before the next render's first question. A value that has not
/// changed is not mentioned, and neither is one the instance was created
/// with: it is in place for the create action, the way Resolve restores a
/// saved project, and a plugin told about it would react as if to an edit.
#[test]
fn a_changed_value_is_told_to_the_plugin_before_the_next_render() {
    let _ledger = image_ledger();
    let Some((_root, bundle, report)) = a_described_bundle("a_changed_value_is_told") else {
        return;
    };
    let Some(probe) = a_probe(&bundle) else {
        skipped("a_changed_value_is_told_to_the_plugin_before_the_next_render");
        return;
    };
    let plugin = plugin_of(&bundle, "com.lumitlab.testplug");
    let descriptor = &described(&report, "com.lumitlab.testplug").descriptor;
    let mut values = ParamSnapshot::new();
    values.set("gain", PropValue::double(0.25));
    probe_call(&probe, b"LumitTestPlugResetProbes ");
    let instance =
        Instance::create(plugin, descriptor, Context::Filter, &values).expect("an instance");
    let token = Epoch::new().token();
    let request = RenderRequest::filter(0.0, a_test_frame(4, 4));
    crate::render::render(plugin, &instance, &request, &token).expect("it rendered");
    let seen = action_log(&probe);
    assert!(
        !seen
            .iter()
            .any(|action| action == actions::INSTANCE_CHANGED),
        "a value it was created with is not a change: {seen:?}"
    );

    instance
        .set_params(values.clone())
        .expect("the values went in");
    probe_call(&probe, b"LumitTestPlugResetProbes ");
    crate::render::render(plugin, &instance, &request, &token).expect("it rendered");
    let seen = action_log(&probe);
    assert!(
        !seen
            .iter()
            .any(|action| action == actions::INSTANCE_CHANGED),
        "an unchanged value is not a change: {seen:?}"
    );

    values.set("gain", PropValue::double(0.75));
    instance
        .set_params(values.clone())
        .expect("the values went in");
    probe_call(&probe, b"LumitTestPlugResetProbes ");
    crate::render::render(plugin, &instance, &request, &token).expect("it rendered");
    let seen = action_log(&probe);
    let changed = seen
        .iter()
        .position(|action| action == actions::INSTANCE_CHANGED)
        .expect("a changed value is told");
    assert_eq!(
        seen.get(changed.wrapping_sub(1)).map(String::as_str),
        Some(actions::BEGIN_INSTANCE_CHANGED),
        "wrapped: {seen:?}"
    );
    assert_eq!(
        seen.get(changed + 1).map(String::as_str),
        Some(actions::END_INSTANCE_CHANGED),
        "wrapped: {seen:?}"
    );
    let render = seen
        .iter()
        .position(|action| action == actions::BEGIN_SEQUENCE_RENDER)
        .expect("it rendered");
    assert!(changed < render, "told before the render, never inside it");

    values.set("gain", PropValue::double(0.9));
    values.quiet.insert("gain".to_owned());
    instance.set_params(values).expect("the values went in");
    probe_call(&probe, b"LumitTestPlugResetProbes ");
    crate::render::render(plugin, &instance, &request, &token).expect("it rendered");
    let seen = action_log(&probe);
    assert!(
        !seen
            .iter()
            .any(|action| action == actions::INSTANCE_CHANGED),
        "an animated value is not told: {seen:?}"
    );
    instance.destroy(plugin).expect("it was destroyed");
}
