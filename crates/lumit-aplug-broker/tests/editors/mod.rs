use super::*;

fn can_show() -> bool {
    cfg!(any(windows, target_os = "macos")) || std::env::var_os("DISPLAY").is_some()
}

#[cfg(not(target_os = "macos"))]
#[test]
fn a_slow_editor_callback_cannot_block_audio_or_polling() {
    if !can_show() {
        return skipped("a_slow_editor_callback_cannot_block_audio_or_polling");
    }
    use lumit_aplug::ipc::proto::EditorCommand;
    use lumit_aplug::process::ParamEvent;
    use std::time::Instant;

    let root = tempfile::tempdir().expect("a scratch directory");
    let flag = root.path().join("busy");
    let mut broker = a_vst3_broker(
        root.path(),
        &[
            ("LUMIT_APLUG_TEST_NATIVE_GESTURE", "idle"),
            ("LUMIT_APLUG_TEST_STALL", flag.to_str().expect("path")),
        ],
    )
    .expect("a broker with the slow editor fixture");
    let plugin_id = broker
        .descriptors()
        .iter()
        .find(|desc| desc.label == name_of(Kind::Gain))
        .expect("gain is available")
        .id
        .clone();
    let instance = broker
        .create_instance(Bring {
            plugin_id,
            rate: 48_000,
            params: vec![(PARAM_GAIN, 0.5)],
            ..Default::default()
        })
        .expect("a live gain instance")
        .instance;
    let events = [ParamEvent {
        time: 0,
        id: PARAM_GAIN,
        value: 0.5,
    }];
    let mut output = a_flat_block(0.0);
    let margin = Duration::from_secs(2);
    broker
        .process(
            instance,
            &a_flat_block(0.125),
            &mut output,
            &events,
            lumit_aplug::transport::Transport::new(0, 0, 48000, None),
            margin,
        )
        .expect("warmup");
    let shared = Exclusive::new(broker);
    std::thread::scope(|scope| {
        let opening = scope.spawn(|| {
            Broker::editor_shared(
                &shared,
                instance,
                EditorCommand::Show {
                    title: "Slow editor".into(),
                    placement: Default::default(),
                },
            )
        });
        let start = Instant::now();
        while !flag.exists() && start.elapsed() < margin {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(flag.exists(), "editor did not start opening");
        let start = Instant::now();
        shared.with(|broker| {
            broker
                .process(
                    instance,
                    &a_flat_block(0.25),
                    &mut output,
                    &events,
                    lumit_aplug::transport::Transport::new(512, 0, 48000, None),
                    margin,
                )
                .expect("audio while opening");
        });
        assert!(output.iter().all(|sample| (*sample - 0.125).abs() < 1e-6));
        eprintln!("audio during window creation {:?}", start.elapsed());
        assert!(flag.exists(), "audio waited for the editor to open");
        opening
            .join()
            .expect("opening thread")
            .expect("open editor");
    });
    shared.with(|broker| {
        for (index, gain) in [0.5, 0.25].into_iter().enumerate() {
            let events = [ParamEvent {
                time: 0,
                id: PARAM_GAIN,
                value: gain,
            }];
            let base = (index as i64 * 17 + 1) * 512;
            if index != 0 {
                std::fs::write(flag.with_extension("armed"), b"").expect("arm the controller");
                broker
                    .process(
                        instance,
                        &a_flat_block(0.125),
                        &mut output,
                        &events,
                        lumit_aplug::transport::Transport::new(base, 0, 48000, None),
                        margin,
                    )
                    .expect("change the gain");
            }
            let start = Instant::now();
            while !flag.exists() && start.elapsed() < margin {
                std::thread::sleep(Duration::from_millis(1));
            }
            assert!(flag.exists(), "callback {index} did not run");
            let start = Instant::now();
            for block in 1..=16 {
                let level = block as f32 / 32.0;
                let gain = if index == 1 && block % 2 == 1 {
                    0.5
                } else {
                    gain
                };
                let events = [ParamEvent {
                    time: 0,
                    id: PARAM_GAIN,
                    value: gain,
                }];
                broker
                    .process(
                        instance,
                        &a_flat_block(level),
                        &mut output,
                        &events,
                        lumit_aplug::transport::Transport::new(base + block * 512, 0, 48000, None),
                        margin,
                    )
                    .expect("process while the window is busy");
                assert!(output
                    .iter()
                    .all(|sample| (*sample - level * gain as f32).abs() < 1e-6));
            }
            let audio = start.elapsed();
            let status = broker.read_editor(instance, false).expect("poll");
            assert!(status.visible);
            eprintln!(
                "callback {index}: 16 blocks {audio:?}, including editor poll {:?}",
                start.elapsed()
            );
            assert!(flag.exists(), "playback waited for callback {index}");
            while flag.exists() && start.elapsed() < margin {
                std::thread::sleep(Duration::from_millis(1));
            }
            assert!(!flag.exists(), "callback {index} did not finish");
        }
    });
    std::thread::scope(|scope| {
        let closing =
            scope.spawn(|| Broker::editor_shared(&shared, instance, EditorCommand::Close));
        let start = Instant::now();
        while !flag.exists() && start.elapsed() < margin {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(flag.exists(), "editor did not start closing");
        let start = Instant::now();
        let held = [ParamEvent {
            time: 0,
            id: PARAM_GAIN,
            value: 0.25,
        }];
        shared.with(|broker| {
            broker
                .process(
                    instance,
                    &a_flat_block(0.25),
                    &mut output,
                    &held,
                    lumit_aplug::transport::Transport::new(34 * 512, 0, 48000, None),
                    margin,
                )
                .expect("audio while closing");
        });
        assert!(output.iter().all(|sample| (*sample - 0.0625).abs() < 1e-6));
        eprintln!("audio during window removal {:?}", start.elapsed());
        assert!(flag.exists(), "audio waited for the editor to close");
        let closed = closing
            .join()
            .expect("closing thread")
            .expect("close editor");
        assert!(!closed.visible);
        assert!(closed.edits.is_empty());
        assert!(
            closed.state.is_none(),
            "playback must not create an edit on close"
        );
    });
    shared.with(|broker| {
        assert!(matches!(
            broker.show_editor(u32::MAX, "Unknown".into(), Default::default()),
            Err(BrokerError::Refused(_))
        ));
        broker
            .process(
                instance,
                &a_flat_block(0.125),
                &mut output,
                &events,
                lumit_aplug::transport::Transport::new(35 * 512, 0, 48000, None),
                margin,
            )
            .expect("audio after a failed open");
        assert!(output.iter().all(|sample| (*sample - 0.0625).abs() < 1e-6));
        assert_eq!(broker.restarts(), 0);
    });
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn a_plugin_busy_in_its_own_window_is_left_running() {
    use lumit_aplug::ipc::proto::EditorCommand;
    use std::time::Instant;

    struct Closing<'a>(&'a Path);

    impl Drop for Closing<'_> {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(self.0);
        }
    }

    let root = tempfile::tempdir().expect("a scratch directory");
    let window = root.path().join("window");
    let mut broker = a_vst3_broker(
        root.path(),
        &[
            ("LUMIT_APLUG_TEST_NATIVE_GESTURE", "idle"),
            (
                "LUMIT_APLUG_TEST_OWN_WINDOW",
                window.to_str().expect("path"),
            ),
        ],
    )
    .expect("a broker with the window fixture");
    let plugin_id = broker
        .descriptors()
        .iter()
        .find(|desc| desc.label == name_of(Kind::Gain))
        .expect("gain is available")
        .id
        .clone();
    let [instance, other] = [0, 1].map(|_| {
        broker
            .create_instance(Bring {
                plugin_id: plugin_id.clone(),
                rate: 48_000,
                params: vec![(PARAM_GAIN, 0.5)],
                ..Default::default()
            })
            .expect("a live gain instance")
            .instance
    });
    let play = |broker: &mut Broker, block: i64, value: f64| {
        let mut output = a_flat_block(0.0);
        let events = [ParamEvent {
            time: 0,
            id: PARAM_GAIN,
            value,
        }];
        broker
            .process(
                instance,
                &a_flat_block(0.5),
                &mut output,
                &events,
                Transport::new(block * 512, 0, 48000, None),
                Duration::from_secs(1),
            )
            .map(|()| output)
    };
    play(&mut broker, 0, 0.5).expect("warmup");
    let shared = Exclusive::new(broker);
    std::thread::scope(|scope| {
        let closing = Closing(&window);
        let opening = scope.spawn(|| {
            Broker::editor_shared(
                &shared,
                instance,
                EditorCommand::Show {
                    title: "Busy editor".into(),
                    placement: Default::default(),
                },
            )
        });
        let start = Instant::now();
        while !window.exists() && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(window.exists(), "the plugin's own window did not open");
        shared.with(|broker| {
            for block in 1..=2 {
                let dry = play(broker, block, 0.25).expect_err("the plugin is busy");
                assert_eq!(dry, "the plugin is busy in its own window");
            }
            broker.destroy(other);
            assert_eq!((broker.strikes(), broker.restarts()), (0, 0));
        });
        let asked = Broker::editor_shared(&shared, instance, EditorCommand::Opening)
            .expect("an answer while the window is open");
        assert!(asked.visible);
        drop(closing);
        let shown = opening.join().expect("opening thread").expect("the editor");
        assert!(shown.visible);
    });
    shared.with(|broker| {
        let output = play(broker, 3, 0.25).expect("audio once the window is closed");
        assert!(output.iter().all(|sample| (*sample - 0.125).abs() < 1e-6));
        assert_eq!((broker.strikes(), broker.restarts()), (0, 0));
    });
}

#[test]
fn a_native_edit_reaches_audio_while_the_gesture_is_held() {
    if !can_show() {
        return skipped("a_native_edit_reaches_audio_while_the_gesture_is_held");
    }
    use lumit_aplug::ipc::proto::EditorPlacement;
    use lumit_aplug::process::ParamEvent;
    #[cfg(windows)]
    use lumit_aplug::win_editor::{dispatch_messages, EditorWindow};
    #[cfg(windows)]
    use std::sync::mpsc::{sync_channel, RecvTimeoutError};

    #[cfg(windows)]
    #[link(name = "user32")]
    unsafe extern "system" {
        fn FindWindowW(class: *const u16, title: *const u16) -> *mut std::ffi::c_void;
        fn GetWindow(window: *mut std::ffi::c_void, command: u32) -> *mut std::ffi::c_void;
        fn GetWindowDpiAwarenessContext(window: *mut std::ffi::c_void) -> isize;
        fn AreDpiAwarenessContextsEqual(left: isize, right: isize) -> i32;
    }

    let root = tempfile::tempdir().expect("a scratch directory");
    let mut broker = a_vst3_broker(root.path(), &[("LUMIT_APLUG_TEST_NATIVE_GESTURE", "held")])
        .expect("a broker with the native gesture fixture");
    let plugin_id = broker
        .descriptors()
        .iter()
        .find(|desc| desc.label == name_of(Kind::Gain))
        .expect("gain is available")
        .id
        .clone();
    let instance = broker
        .create_instance(Bring {
            plugin_id,
            rate: 48_000,
            params: vec![(PARAM_GAIN, 1.0)],
            ..Default::default()
        })
        .expect("a live gain instance")
        .instance;
    let original = [ParamEvent {
        time: 0,
        id: PARAM_GAIN,
        value: 1.0,
    }];
    let input = a_flat_block(0.125);
    let mut output = a_flat_block(0.0);
    let margin = Duration::from_secs(2);
    broker
        .process(
            instance,
            &input,
            &mut output,
            &original,
            lumit_aplug::transport::Transport::new(0, 0, 48000, None),
            margin,
        )
        .expect("original mix");
    assert!((output[0] - 0.125).abs() < 1e-6);
    #[cfg(windows)]
    let (placement, title, quit, owner_thread) = {
        let (ready, owner) = sync_channel(1);
        let (quit, close) = sync_channel::<()>(1);
        let owner_thread = std::thread::spawn(move || {
            let window = EditorWindow::new("Lumit audio test owner", EditorPlacement::default())
                .expect("owner window");
            ready
                .send(window.handle() as usize as u64)
                .expect("owner handle");
            while close.recv_timeout(Duration::from_millis(4)) == Err(RecvTimeoutError::Timeout) {
                dispatch_messages();
            }
        });
        let placement = EditorPlacement {
            owner: owner.recv().expect("owner handle"),
            ..Default::default()
        };
        let title: Vec<u16> = "Lumit test gain".encode_utf16().chain([0]).collect();
        (placement, title, quit, owner_thread)
    };
    #[cfg(not(windows))]
    let placement = EditorPlacement::default();
    broker
        .show_editor(instance, "Lumit test gain".into(), placement.clone())
        .expect("open editor");
    #[cfg(windows)]
    let window = {
        let window = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) };
        assert!(!window.is_null());
        assert!(unsafe { GetWindow(window, 4) }.is_null());
        let dpi_context = unsafe { GetWindowDpiAwarenessContext(window) };
        assert_ne!(unsafe { AreDpiAwarenessContextsEqual(dpi_context, -4) }, 0);
        window
    };
    broker
        .process(
            instance,
            &input,
            &mut output,
            &original,
            lumit_aplug::transport::Transport::new(512, 0, 48000, None),
            margin,
        )
        .expect("editing mix");
    let edit = broker
        .read_editor(instance, false)
        .expect("open editor status");
    assert!(edit.visible);
    assert!(edit.edits.is_empty());
    assert!((output[0] - 0.125).abs() > 0.001);
    broker
        .show_editor(instance, "Lumit test gain".into(), placement)
        .expect("raise editor");
    #[cfg(windows)]
    assert_eq!(
        unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) },
        window
    );
    let closed = broker.read_editor(instance, true).expect("close editor");
    assert!(!closed.visible);
    assert!(closed.origin.is_some());
    assert_eq!(closed.edits.len(), 1);
    let [first, last] = closed.edits[0].points.as_slice() else {
        panic!("incomplete drag");
    };
    assert_eq!(first.param, PARAM_GAIN);
    assert!(first.age_ns >= last.age_ns && first.value != last.value);
    let (id, gain) = (&last.param, &last.value);
    assert_eq!(*id, PARAM_GAIN);
    assert!((output[0] - 0.125 * *gain as f32).abs() < 1e-6);
    let automation = [ParamEvent {
        time: 0,
        id: PARAM_GAIN,
        value: 0.125,
    }];
    broker
        .process(
            instance,
            &input,
            &mut output,
            &automation,
            lumit_aplug::transport::Transport::new(768, 0, 48000, None),
            margin,
        )
        .expect("pending mix");
    assert!((output[0] - 0.125 * *gain as f32).abs() < 1e-6);
    broker
        .accept_editor(instance, closed.edits[0].serial)
        .expect("gesture saved");
    let committed = [ParamEvent {
        time: 0,
        id: PARAM_GAIN,
        value: *gain,
    }];
    broker
        .process(
            instance,
            &input,
            &mut output,
            &committed,
            lumit_aplug::transport::Transport::new(1024, 0, 48000, None),
            margin,
        )
        .expect("committed mix");
    broker
        .process(
            instance,
            &input,
            &mut output,
            &original,
            lumit_aplug::transport::Transport::new(1536, 0, 48000, None),
            margin,
        )
        .expect("undo mix");
    assert!((output[0] - 0.125).abs() < 1e-6);
    #[cfg(windows)]
    {
        quit.send(()).expect("close owner");
        owner_thread.join().expect("owner thread");
    }
}

#[test]
fn closing_an_editor_while_paused_keeps_native_only_edits_in_its_saved_state() {
    if !can_show() {
        return skipped(
            "closing_an_editor_while_paused_keeps_native_only_edits_in_its_saved_state",
        );
    }
    let root = tempfile::tempdir().expect("a scratch directory");
    let mut broker = a_vst3_broker(
        root.path(),
        &[("LUMIT_APLUG_TEST_NATIVE_GESTURE", "held-native")],
    )
    .expect("a broker with a native-only control");
    let descriptor = broker
        .descriptors()
        .iter()
        .find(|desc| desc.label == name_of(Kind::Gain))
        .expect("gain is available");
    assert_eq!(descriptor.rows().count(), 0);
    let bring = Bring {
        plugin_id: descriptor.id.clone(),
        rate: 48_000,
        ..Default::default()
    };
    let instance = broker
        .create_instance(bring.clone())
        .expect("paused gain")
        .instance;
    broker
        .show_editor(
            instance,
            "Lumit native-only gain".into(),
            Default::default(),
        )
        .expect("open editor");
    let closed = broker.read_editor(instance, true).expect("close editor");
    assert!(!closed.visible);
    let state = closed.state.expect("native-only state");
    broker.destroy(instance);
    let reopened = broker
        .create_instance(Bring {
            state: Some(state),
            ..bring
        })
        .expect("reload gain")
        .instance;
    let mut output = a_flat_block(0.0);
    broker
        .process(
            reopened,
            &a_flat_block(0.125),
            &mut output,
            &[],
            lumit_aplug::transport::Transport::new(0, 0, 48000, None),
            Duration::from_secs(2),
        )
        .expect("reloaded mix");
    assert!((output[0] - 0.125).abs() > 0.001);
}

#[test]
fn editor_wakes_the_host_without_audio_and_keeps_the_gesture_until_accepted(
) -> Result<(), Box<dyn std::error::Error>> {
    if !can_show() {
        skipped("editor_wakes_the_host_without_audio_and_keeps_the_gesture_until_accepted");
        return Ok(());
    }
    let root = tempfile::tempdir()?;
    let mut broker = a_vst3_broker(root.path(), &[("LUMIT_APLUG_TEST_NATIVE_GESTURE", "pulse")])
        .ok_or("editor broker")?;
    let plugin_id = broker
        .descriptors()
        .iter()
        .find(|desc| desc.label == name_of(Kind::Gain))
        .ok_or("gain")?
        .id
        .clone();
    let instance = broker
        .create_instance(Bring {
            plugin_id,
            rate: 48000,
            params: vec![(PARAM_GAIN, 1.0)],
            ..Default::default()
        })?
        .instance;
    let (send, receive) = std::sync::mpsc::sync_channel(2);
    let signal: Arc<dyn Fn(bool) + Send + Sync> = Arc::new(move |live| {
        let _ = send.try_send(live);
    });
    broker.watch_editor(instance, &signal)?;
    broker.show_editor(instance, "Lumit gesture".into(), Default::default())?;
    let wait = Duration::from_secs(3);
    let edit = loop {
        assert!(receive.recv_timeout(wait)?);
        let status = broker.read_editor(instance, false)?;
        assert!(status.visible);
        if !status.edits.is_empty() {
            break status;
        }
    };
    assert!(edit
        .reported
        .elapsed_ns()
        .is_some_and(|delay| delay < wait.as_nanos() as u64));
    let [gesture] = edit.edits.as_slice() else {
        return Err("wrong number of edits".into());
    };
    let [start, .., end] = gesture.points.as_slice() else {
        return Err("lost samples".into());
    };
    assert!((3..=1024).contains(&gesture.points.len()));
    assert!(gesture.points.windows(2).all(|p| p[0].value < p[1].value));
    assert!(start.age_ns >= end.age_ns);
    assert_eq!((start.value, end.value), (0.5, 2.0));
    let mut output = a_flat_block(0.0);
    broker.process(
        instance,
        &a_flat_block(0.125),
        &mut output,
        &[],
        lumit_aplug::transport::Transport::new(0, 0, 48000, None),
        wait,
    )?;
    assert!((output[0] - 0.125 * end.value as f32).abs() < 1e-6);
    broker.accept_editor(instance, gesture.serial)?;
    let closed = broker.read_editor(instance, true)?;
    assert!(!closed.visible && closed.edits.is_empty());
    assert_eq!(broker.restarts(), 0);
    Ok(())
}
