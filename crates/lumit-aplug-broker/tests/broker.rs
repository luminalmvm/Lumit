//! What the broker is for: the plugin dies and the mix does not
//! (docs/impl/audio-plugins.md §7 plan 5, the Gate-4 shape).
//!
//! These are the tests that can only be written against a real second process —
//! a plugin that aborts partway through a block, one that never comes back, and
//! one the user switches off while it is playing. The plugin is told to
//! misbehave through the broker's environment, because a plugin in another
//! process cannot be reached any other way.
//!
//! The same fixture is laid out **both ways** — a `.clap` file and a `.vst3`
//! bundle — and driven through the same broker binary. The VST3 cases near the
//! end are not a second suite: they are the same assertions, asked of a
//! standard whose front end is the only thing that changed.
//!
//! They live in this crate rather than in `lumit-aplug` for one flat Cargo
//! reason: `CARGO_BIN_EXE_lumit-aplug-broker` exists only inside the package
//! that owns the binary, and Cargo does not build a dependency's binaries.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use lumit_aplug::def::{BlockJob, BrokerHost};
use lumit_aplug::exclusive::Exclusive;
use lumit_aplug::ipc::proto::Bring;
use lumit_aplug::{
    def::AudioHost, def::InstanceSetup, discover::scan_brokered, discover::scan_brokered_reporting,
    discover::ScanCache, ipc::broker::nothing_disabled, ipc::broker::Broker,
    ipc::broker::BrokerConfig, ipc::broker::BrokerError, ipc::broker::DisableList,
    process::INTERLEAVED_LEN,
};
use lumit_aplug_testplug::{Kind, CRASH_ON_BLOCK_ENV, HANG_ENV, PARAM_GAIN};

fn cdylib_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "lumit_aplug_testplug.dll"
    } else if cfg!(target_os = "macos") {
        "liblumit_aplug_testplug.dylib"
    } else {
        "liblumit_aplug_testplug.so"
    }
}

fn built_cdylib() -> Option<PathBuf> {
    let name = cdylib_name();
    let exe = std::env::current_exe().ok()?;
    let mut dir = exe.parent()?;
    for _ in 0..3 {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
        let in_deps = dir.join("deps").join(name);
        if in_deps.is_file() {
            return Some(in_deps);
        }
        dir = dir.parent()?;
    }
    None
}

/// Lay the test plugin out as a `.clap` file in `root`.
///
/// Unlike the in-process tests, each case gets its **own copy**: the plugin's
/// logs are statics inside a loaded library, and the library here is loaded in
/// another process that is about to be killed, so there is nothing to share.
fn a_module_in(root: &Path) -> Option<PathBuf> {
    let source = built_cdylib()?;
    let target = root.join("lumit-test.clap");
    std::fs::copy(&source, &target).ok()?;
    Some(target)
}

/// Lay the test plugin out as a `.vst3` **bundle** in `root`.
///
/// The same library, the other face: a folder with the binary at
/// `Contents/<architecture>/`, which is what a real installer writes and what
/// the host has to walk. One broker binary serves either shape — the file's own
/// name is what says which standard it speaks — so every test below this line
/// runs the same broker, the same ring and the same watchdog the CLAP ones do.
fn a_vst3_bundle_in(root: &Path) -> Option<PathBuf> {
    let source = built_cdylib()?;
    let bundle = root.join("lumit-test.vst3");
    let architecture = if cfg!(target_os = "windows") {
        "x86_64-win"
    } else if cfg!(target_os = "macos") {
        "MacOS"
    } else {
        "x86_64-linux"
    };
    let inside = bundle.join("Contents").join(architecture);
    std::fs::create_dir_all(&inside).ok()?;
    std::fs::copy(&source, inside.join("lumit-test.vst3")).ok()?;
    Some(bundle)
}

fn name_of(kind: Kind) -> String {
    String::from_utf8_lossy(kind.name())
        .trim_end_matches('\0')
        .to_string()
}

fn a_vst3_broker(root: &Path, env: &[(&str, &str)]) -> Option<Broker> {
    let bundle = a_vst3_bundle_in(root)?;
    let mut config = BrokerConfig::new(bundle);
    config.quirks.block_floor = Duration::from_millis(200);
    config.exe = Some(PathBuf::from(env!("CARGO_BIN_EXE_lumit-aplug-broker")));
    config.disabled = nothing_disabled();
    config.env = env
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect();

    let mut broker = Broker::spawn(config).expect("a broker");
    broker.describe().expect("a description");
    Some(broker)
}

fn skipped(test: &str) {
    eprintln!(
        "{test}: skipped — {} was not found in the target directory. \
         Build it first: cargo build -p lumit-aplug-testplug",
        cdylib_name()
    );
}

#[cfg(windows)]
#[test]
fn a_slow_editor_callback_cannot_block_audio_or_polling() {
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
            0,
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
                    512,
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
                        base,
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
                        base + block * 512,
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
                    34 * 512,
                    margin,
                )
                .expect("audio while closing");
        });
        assert!(output.iter().all(|sample| (*sample - 0.0625).abs() < 1e-6));
        eprintln!("audio during window removal {:?}", start.elapsed());
        assert!(flag.exists(), "audio waited for the editor to close");
        assert!(
            !closing
                .join()
                .expect("closing thread")
                .expect("close editor")
                .visible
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
                35 * 512,
                margin,
            )
            .expect("audio after a failed open");
        assert!(output.iter().all(|sample| (*sample - 0.0625).abs() < 1e-6));
        assert_eq!(broker.restarts(), 0);
    });
}

#[cfg(windows)]
#[test]
fn a_native_edit_reaches_audio_while_the_gesture_is_held() {
    use lumit_aplug::ipc::proto::EditorPlacement;
    use lumit_aplug::process::ParamEvent;
    use lumit_aplug::win_editor::{dispatch_messages, EditorWindow};
    use std::sync::mpsc::{channel, RecvTimeoutError};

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
        .process(instance, &input, &mut output, &original, 0, margin)
        .expect("original mix");
    assert!((output[0] - 0.125).abs() < 1e-6);
    let (ready, owner) = channel();
    let (quit, close) = channel::<()>();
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
    broker
        .show_editor(instance, "Lumit test gain".into(), placement.clone())
        .expect("open editor");
    let window = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) };
    assert!(!window.is_null());
    assert!(unsafe { GetWindow(window, 4) }.is_null());
    let dpi_context = unsafe { GetWindowDpiAwarenessContext(window) };
    assert_ne!(unsafe { AreDpiAwarenessContextsEqual(dpi_context, -4) }, 0);
    broker
        .process(instance, &input, &mut output, &original, 512, margin)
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
        .process(instance, &input, &mut output, &automation, 768, margin)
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
        .process(instance, &input, &mut output, &committed, 1024, margin)
        .expect("committed mix");
    broker
        .process(instance, &input, &mut output, &original, 1536, margin)
        .expect("undo mix");
    assert!((output[0] - 0.125).abs() < 1e-6);
    quit.send(()).expect("close owner");
    owner_thread.join().expect("owner thread");
}

fn plugin_id(kind: Kind) -> String {
    String::from_utf8_lossy(kind.id())
        .trim_end_matches('\0')
        .to_string()
}

#[cfg(windows)]
#[test]
fn closing_an_editor_while_paused_keeps_native_only_edits_in_its_saved_state() {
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
            0,
            Duration::from_secs(2),
        )
        .expect("reloaded mix");
    assert!((output[0] - 0.125).abs() > 0.001);
}

fn a_broker(root: &Path, env: &[(&str, &str)], disabled: &DisableList) -> Option<Broker> {
    let module = a_module_in(root)?;
    let mut config = BrokerConfig::new(module);
    // The shipped floor under a block deadline is one block period, eleven
    // milliseconds. That is too tight to tell a hung plugin from a slow build
    // machine, so the floor is raised — which is exactly what a quirks-table
    // entry writes, and the point: the override is the mechanism, not a test
    // hook. A hang then costs 200 ms three times, and nothing else waits.
    config.quirks.block_floor = Duration::from_millis(200);
    config.exe = Some(PathBuf::from(env!("CARGO_BIN_EXE_lumit-aplug-broker")));
    config.disabled = Arc::clone(disabled);
    config.env = env
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect();

    let mut broker = Broker::spawn(config).expect("a broker");
    broker.describe().expect("a description");
    Some(broker)
}

fn a_gain_host(broker: Arc<Exclusive<Broker>>, gain: f64) -> BrokerHost {
    let setup = InstanceSetup {
        plugin_id: plugin_id(Kind::Gain),
        params: vec![(PARAM_GAIN, gain)],
        ..InstanceSetup::default()
    };
    BrokerHost::open(broker, &setup).expect("an instance")
}

fn a_flat_block(value: f32) -> Vec<f32> {
    vec![value; INTERLEAVED_LEN]
}

fn a_batch(host: &BrokerHost, count: usize, value: f32) -> (Vec<f32>, Vec<Option<String>>) {
    let input = a_flat_block(value);
    let jobs: Vec<BlockJob<'_>> = (0..count)
        .map(|index| BlockJob::new(&input, &[], (index * 512) as i64))
        .collect();
    let mut outputs = vec![0.0f32; count * INTERLEAVED_LEN];
    let answers = host.process_batch(&jobs, &mut outputs);
    let failures = answers
        .into_iter()
        .map(|answer| answer.err().map(|error| error.to_string()))
        .collect();
    (outputs, failures)
}

fn first_of(outputs: &[f32], index: usize) -> f32 {
    outputs[index * INTERLEAVED_LEN]
}

#[test]
fn a_brokered_scan_offers_the_effects_without_opening_a_module_here() {
    let Ok(root) = tempfile::tempdir() else {
        return;
    };
    let vendor = root.path().join("vendor").join("suite");
    std::fs::create_dir_all(&vendor).expect("vendor directory");
    if a_module_in(&vendor).is_none() {
        return skipped("a_brokered_scan_offers_the_effects_without_opening_a_module_here");
    }
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_lumit-aplug-broker"));
    let outcome = scan_brokered(
        &[root.path().to_path_buf()],
        &nothing_disabled(),
        Some(&exe),
    );

    let names: Vec<&str> = outcome
        .found
        .iter()
        .map(|plugin| plugin.match_name.as_str())
        .collect();
    assert!(
        names.contains(&"clap:com.lumit.aplug.testplug.gain"),
        "the gain effect should be offered: {names:?}"
    );
    assert!(
        !names.iter().any(|name| name.contains("instrument")),
        "an instrument is not an effect: {names:?}"
    );
    assert!(
        outcome
            .skipped
            .iter()
            .any(|line| line.contains("instrument") && line.contains("no audio input")),
        "and its refusal is one calm line: {:?}",
        outcome.skipped
    );
}

#[test]
fn a_sidechain_crosses_the_broker_without_becoming_the_main_input() {
    let root = tempfile::tempdir().expect("test directory");
    let Some(broker) = a_broker(root.path(), &[], &nothing_disabled()) else {
        return skipped("a_sidechain_crosses_the_broker_without_becoming_the_main_input");
    };
    let setup = InstanceSetup {
        plugin_id: plugin_id(Kind::Gain),
        params: vec![(PARAM_GAIN, 1.0)],
        rate: 48_000,
        ..InstanceSetup::default()
    };
    let host = BrokerHost::open_routed(
        Arc::new(Exclusive::new(broker)),
        &setup,
        lumit_aplug::ipc::proto::PortSetup {
            mono: false,
            sidechain: true,
        },
    )
    .expect("separate input port");
    let mut main = a_flat_block(0.5);
    let mut sidechain = a_flat_block(0.25);
    sidechain[1] = 0.75;
    let mut out = a_flat_block(0.0);
    host.process_routed(&main, Some(&sidechain), &mut out, &[], 0)
        .expect("routed block");
    assert_eq!(&out[..4], &[0.25, 0.25, 0.375, 0.375]);
    main.fill(0.0);
    host.process_routed(&main, Some(&sidechain), &mut out, &[], 512)
        .expect("silence");
    assert!(out.iter().all(|sample| *sample == 0.0));
}

#[test]
fn rescan_moves_processing_and_editor_together_and_releases_old_modules(
) -> Result<(), Box<dyn std::error::Error>> {
    use lumit_aplug::catalogue::{current, publish};
    let first = tempfile::tempdir()?;
    let Some(_) = a_module_in(first.path()) else {
        skipped("rescan_moves_processing_and_editor_together_and_releases_old_modules");
        return Ok(());
    };
    let second = tempfile::tempdir()?;
    let second_binary = a_module_in(second.path()).ok_or("copy")?;
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_lumit-aplug-broker"));
    let mut cache = ScanCache::default();
    let disabled = nothing_disabled();
    let mut scan = |root: &Path| {
        let outcome = scan_brokered_reporting(
            &[root.to_path_buf()],
            &disabled,
            Some(&exe),
            &mut cache,
            &mut |_, _, _| {},
        );
        publish(outcome.found)
    };
    let name = "clap:com.lumit.aplug.testplug.gain";
    assert!(scan(first.path()).changed);
    let original = current(name).ok_or("installed")?;
    let weak = Arc::downgrade(&original);
    for _ in 0..5 {
        assert!(!scan(first.path()).changed);
        assert!(Arc::ptr_eq(&original, &current(name).ok_or("unchanged")?));
    }
    assert!(scan(second.path()).changed);
    let moved = current(name).ok_or("moved")?;
    assert_eq!(moved.module, second_binary);
    assert!(std::ptr::eq(original.definition, moved.definition));
    drop(original);
    assert!(weak.upgrade().is_none());
    let later = std::time::SystemTime::now() + Duration::from_secs(60);
    std::fs::OpenOptions::new()
        .write(true)
        .open(&second_binary)?
        .set_modified(later)?;
    assert!(scan(second.path()).changed);
    let replaced = current(name).ok_or("changed binary")?;
    assert!(!Arc::ptr_eq(&moved, &replaced));
    assert!(std::ptr::eq(moved.definition, replaced.definition));
    let id = moved.descriptor.id.clone();
    disabled.lock().map_err(|_| "disable")?.insert(id.clone());
    assert!(scan(second.path()).changed);
    assert!(current(name).is_none());
    disabled.lock().map_err(|_| "enable")?.remove(&id);
    assert!(scan(second.path()).changed);
    assert!(std::ptr::eq(
        current(name).ok_or("enabled")?.definition,
        moved.definition
    ));
    assert!(publish(Vec::new()).changed);
    assert!(current(name).is_none());
    Ok(())
}

#[test]
fn a_verified_module_is_offered_from_the_cache_without_a_broker() {
    let Ok(root) = tempfile::tempdir() else {
        return;
    };
    let Some(module) = a_module_in(root.path()) else {
        return skipped("a_verified_module_is_offered_from_the_cache_without_a_broker");
    };
    let paths = [root.path().to_path_buf()];
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_lumit-aplug-broker"));
    let mut cache = ScanCache::default();
    let _ = scan_brokered_reporting(
        &paths,
        &nothing_disabled(),
        Some(&exe),
        &mut cache,
        &mut |_, _, _| {},
    );

    let nowhere = root.path().join("no-broker-here");
    let outcome = scan_brokered_reporting(
        &paths,
        &nothing_disabled(),
        Some(&nowhere),
        &mut cache,
        &mut |_, _, _| {},
    );
    assert!(
        outcome
            .found
            .iter()
            .any(|plugin| plugin.match_name == "clap:com.lumit.aplug.testplug.gain"),
        "the cache should answer: {:?}",
        outcome.skipped
    );

    let later = std::time::SystemTime::now() + Duration::from_secs(60);
    let touched = std::fs::File::options()
        .write(true)
        .open(&module)
        .and_then(|file| file.set_modified(later));
    assert!(touched.is_ok(), "{touched:?}");
    let outcome = scan_brokered_reporting(
        &paths,
        &nothing_disabled(),
        Some(&nowhere),
        &mut cache,
        &mut |_, _, _| {},
    );
    assert!(outcome.found.is_empty(), "a changed file was offered stale");
}

#[test]
fn a_switched_off_plugin_is_never_described_in_the_broker_either() {
    let Ok(root) = tempfile::tempdir() else {
        return;
    };
    let disabled: DisableList = Arc::new(Mutex::new([plugin_id(Kind::Gain)].into_iter().collect()));
    let Some(mut broker) = a_broker(root.path(), &[], &disabled) else {
        return skipped("a_switched_off_plugin_is_never_described_in_the_broker_either");
    };
    assert!(
        !broker
            .descriptors()
            .iter()
            .any(|descriptor| descriptor.id == plugin_id(Kind::Gain)),
        "the list travels with the question, so the plugin is never created"
    );
    assert_eq!(broker.descriptors().len(), 6);
    assert!(matches!(
        broker.create_instance(Bring {
            plugin_id: plugin_id(Kind::Gain),
            rate: 48_000,
            ..Default::default()
        }),
        Err(BrokerError::Disabled)
    ));
}

#[test]
fn a_crash_costs_exactly_one_block_and_the_blocks_after_it_flow() {
    let Ok(root) = tempfile::tempdir() else {
        return;
    };
    let Some(broker) = a_broker(
        root.path(),
        &[(CRASH_ON_BLOCK_ENV, "1")],
        &nothing_disabled(),
    ) else {
        return skipped("a_crash_costs_exactly_one_block_and_the_blocks_after_it_flow");
    };
    let broker = Arc::new(Exclusive::new(broker));
    let setup = InstanceSetup {
        plugin_id: plugin_id(Kind::Crash),
        ..InstanceSetup::default()
    };
    let host = BrokerHost::open(Arc::clone(&broker), &setup).expect("an instance");

    let (outputs, failures) = a_batch(&host, 3, 0.25);

    assert_eq!(
        failures.iter().filter(|failure| failure.is_some()).count(),
        1,
        "a dying plugin costs exactly one block: {failures:?}"
    );
    assert!(failures[1].is_some(), "and it is the block it died in");
    assert!(
        (first_of(&outputs, 0) - 0.25).abs() < 1e-6,
        "the block before is the plugin's own work"
    );
    assert!(
        (first_of(&outputs, 2) - 0.25).abs() < 1e-6,
        "and so is the block after, through a process that did not exist a \
         moment ago, with an instance nobody rebuilt by hand"
    );

    broker.with(|broker| {
        assert!(!broker.is_disabled(), "one crash is not three");
        assert!(
            broker.restarts() >= 1,
            "the broker must have been restarted"
        );
    });
}

#[test]
fn a_late_block_leaves_the_running_instance_intact() {
    let root = tempfile::tempdir().expect("a scratch directory");
    let broker = a_broker(root.path(), &[(HANG_ENV, "slow")], &nothing_disabled())
        .expect("a broker with late audio");
    let broker = Arc::new(Exclusive::new(broker));
    let setup = InstanceSetup {
        plugin_id: plugin_id(Kind::Hang),
        ..Default::default()
    };
    let host = BrokerHost::open(Arc::clone(&broker), &setup).expect("an instance");
    let (outputs, failures) = a_batch(&host, 3, 0.75);
    assert!(failures[0]
        .as_deref()
        .is_some_and(|error| error.contains("deadline")));
    assert!(failures[1..].iter().all(Option::is_none), "{failures:?}");
    assert!((first_of(&outputs, 1) - 0.75).abs() < 1e-6);
    assert_eq!(broker.with(|broker| broker.restarts()), 0);
}

#[test]
fn a_hang_trips_the_deadline_and_the_third_strike_disables_the_plugin() {
    let Ok(root) = tempfile::tempdir() else {
        return;
    };
    let Some(broker) = a_broker(root.path(), &[(HANG_ENV, "1")], &nothing_disabled()) else {
        return skipped("a_hang_trips_the_deadline_and_the_third_strike_disables_the_plugin");
    };
    let broker = Arc::new(Exclusive::new(broker));
    let setup = InstanceSetup {
        plugin_id: plugin_id(Kind::Hang),
        ..InstanceSetup::default()
    };
    let host = BrokerHost::open(Arc::clone(&broker), &setup).expect("an instance");

    let (_, failures) = a_batch(&host, 85, 0.75);
    assert!(
        failures.iter().all(Option::is_some),
        "a block that never came back is failed, and the caller ships it dry: \
         {failures:?}"
    );

    let restarts = broker.with(|broker| {
        assert!(
            broker.is_disabled(),
            "three consecutive failures put the plugin away for the session"
        );
        broker.restarts()
    });

    let (_, again) = a_batch(&host, 2, 0.75);
    assert!(again.iter().all(Option::is_some));
    assert_eq!(
        broker.with(|broker| broker.restarts()),
        restarts,
        "a disabled plugin is not retried"
    );
}

#[test]
fn a_plugin_switched_off_mid_session_is_skipped_on_the_next_batch() {
    let Ok(root) = tempfile::tempdir() else {
        return;
    };
    let disabled = nothing_disabled();
    let Some(broker) = a_broker(root.path(), &[], &disabled) else {
        return skipped("a_plugin_switched_off_mid_session_is_skipped_on_the_next_batch");
    };
    let broker = Arc::new(Exclusive::new(broker));
    let host = a_gain_host(Arc::clone(&broker), 0.5);

    let (outputs, failures) = a_batch(&host, 2, 1.0);
    assert!(failures.iter().all(Option::is_none), "{failures:?}");
    assert!((first_of(&outputs, 0) - 0.5).abs() < 1e-6);

    disabled
        .lock()
        .expect("the list")
        .insert(plugin_id(Kind::Gain));

    let (outputs, failures) = a_batch(&host, 2, 1.0);
    assert!(
        failures.iter().all(Option::is_some),
        "the next batch reads the list and skips the plugin: {failures:?}"
    );
    assert!(
        failures[0]
            .as_deref()
            .is_some_and(|why| why.contains("switched off")),
        "and it says which kind of skip it was: {failures:?}"
    );
    assert_eq!(
        first_of(&outputs, 0),
        0.0,
        "nothing was played, so nothing was written"
    );
    assert!(
        !broker.with(|broker| broker.is_disabled()),
        "switching a plugin off is not a strike against it"
    );
}

#[test]
fn a_dying_vst3_broker_costs_the_chain_one_dry_block_and_no_hole() {
    let Ok(root) = tempfile::tempdir() else {
        return;
    };
    let Some(broker) = a_vst3_broker(root.path(), &[(CRASH_ON_BLOCK_ENV, "1")]) else {
        return skipped("a_dying_vst3_broker_costs_the_chain_one_dry_block_and_no_hole");
    };
    let Some(crash) = broker
        .descriptors()
        .iter()
        .find(|descriptor| descriptor.label == name_of(Kind::Crash))
        .map(|descriptor| descriptor.id.clone())
    else {
        return;
    };
    let broker = Arc::new(Exclusive::new(broker));
    let setup = InstanceSetup {
        plugin_id: crash,
        ..InstanceSetup::default()
    };
    let host = BrokerHost::open(Arc::clone(&broker), &setup).expect("an instance");
    let link = lumit_core::fx::audio_chain::ChainLink {
        processor: Arc::new(lumit_aplug::def::HostedAudio::new(
            Arc::new(host),
            Vec::new(),
        )),
        values: Vec::new(),
    };

    let frames = 3 * lumit_core::fx::audio_chain::AUDIO_BLOCK_FRAMES;
    let input = vec![0.25f32; frames * lumit_core::fx::audio_chain::AUDIO_CHANNELS];
    let out = lumit_core::fx::audio_chain::run_chain(&[link], &input);

    assert_eq!(
        out.dry_blocks, 1,
        "a dying VST3 plugin costs the chain exactly one block"
    );
    assert_eq!(out.samples.len(), input.len(), "and no samples at all");
    assert!(
        out.samples.iter().all(|s| (*s - 0.25).abs() < 1e-6),
        "the sound runs through unbroken — the dry block is the input, and the \
         blocks either side are the plugin's own work through a process that \
         did not exist a moment ago"
    );

    broker.with(|broker| {
        assert!(!broker.is_disabled(), "the session carries on");
        assert!(
            broker.restarts() >= 1,
            "and the broker was restarted under it"
        );
    });
}

#[test]
fn a_broker_that_speaks_another_protocol_is_refused() {
    let Ok(root) = tempfile::tempdir() else {
        return;
    };
    let Some(module) = a_module_in(root.path()) else {
        return skipped("a_broker_that_speaks_another_protocol_is_refused");
    };
    let mut config = BrokerConfig::new(module);
    config.exe = Some(PathBuf::from(env!("CARGO_BIN_EXE_lumit-aplug-broker")));
    config.env = vec![("LUMIT_APLUG_BROKER_PROTOCOL".to_owned(), "99".to_owned())];

    match Broker::spawn(config) {
        Err(BrokerError::ProtocolMismatch { theirs, ours }) => {
            assert_eq!(theirs, 99);
            assert_eq!(ours, lumit_aplug::ipc::proto::PROTOCOL_VERSION);
        }
        Err(other) => panic!("expected a version refusal, got {other}"),
        Ok(_) => panic!("a broker of another version must be refused, not believed"),
    }
}

#[test]
fn sound_and_state_cross_the_boundary_intact() {
    let Ok(root) = tempfile::tempdir() else {
        return;
    };
    let Some(broker) = a_broker(root.path(), &[], &nothing_disabled()) else {
        return skipped("sound_and_state_cross_the_boundary_intact");
    };
    let broker = Arc::new(Exclusive::new(broker));
    let host = a_gain_host(Arc::clone(&broker), 0.5);

    // Halving is exact in binary, so this is sample for sample and not
    // approximate — which is also what proves the ring, the de-interleave and
    // the re-interleave all put every sample back where it came from.
    let input: Vec<f32> = (0..INTERLEAVED_LEN)
        .map(|index| index as f32 / INTERLEAVED_LEN as f32)
        .collect();
    let mut output = vec![0.0f32; INTERLEAVED_LEN];
    host.process(&input, &mut output, &[], 0).expect("a block");
    let expected: Vec<f32> = input.iter().map(|sample| sample * 0.5).collect();
    assert_eq!(output, expected);

    let blob: Vec<u8> = (0u8..=255).cycle().take(4096).collect();
    let echo = InstanceSetup {
        plugin_id: plugin_id(Kind::StateEcho),
        state: Some(blob.clone()),
        ..InstanceSetup::default()
    };
    let stateful = BrokerHost::open(Arc::clone(&broker), &echo).expect("an instance");
    assert_eq!(stateful.save().expect("it saves"), blob);
}

#[test]
fn a_handle_the_broker_never_minted_is_answered_rather_than_followed() {
    let Ok(root) = tempfile::tempdir() else {
        return;
    };
    let Some(mut broker) = a_broker(root.path(), &[], &nothing_disabled()) else {
        return skipped("a_handle_the_broker_never_minted_is_answered_rather_than_followed");
    };
    match broker.save(7) {
        Err(BrokerError::Refused(why)) => assert!(why.contains("no such plugin instance"), "{why}"),
        other => panic!("a forged handle must be refused: {other:?}"),
    }
    assert_eq!(broker.strikes(), 1);
    assert!(!broker.is_disabled());

    let created = broker
        .create_instance(Bring {
            plugin_id: plugin_id(Kind::Gain),
            ..Bring::default()
        })
        .expect("an instance");
    assert_eq!(broker.strikes(), 0, "a good action clears the count");
    broker.destroy(created.instance);
}
