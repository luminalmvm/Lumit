//! What the broker is for: the plugin dies and the session does not.
//!
//! These are the tests that can only be written against a real second process —
//! a plugin that crashes, one that never comes back, one that shouts, and one
//! that wants eleven frames at once. The plugin is told to misbehave through the
//! broker's environment, because a plugin in another process cannot be reached
//! any other way.
//!
//! They live in this crate rather than in `lumit-ofx` for one flat Cargo reason:
//! `CARGO_BIN_EXE_lumit-ofx-broker` exists only inside the package that owns the
//! binary, and Cargo does not build a dependency's binaries.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use lumit_ofx::bundle::BUNDLE_ARCH_DIR;
use lumit_ofx::image::Frame16;
use lumit_ofx::instance::ParamSnapshot;
use lumit_ofx::ipc::shm::Ring;
use lumit_ofx::props::PropValue;
use lumit_ofx::render::RenderRequest;
use lumit_ofx::{
    describe::Context, image::RectI, ipc::broker::Broker, ipc::broker::BrokerConfig,
    ipc::broker::BrokerError,
};

const PASSTHROUGH: &str = "com.lumitlab.testplug.passthrough";

/// The frame size every test works at. Small on purpose: the ring is sized from
/// it, and a test that allocated a 4K ring per case would be measuring the
/// allocator.
const FRAME: (usize, usize) = (8, 8);

fn test_plugin_file_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "lumit_ofx_testplug.dll"
    } else if cfg!(target_os = "macos") {
        "liblumit_ofx_testplug.dylib"
    } else {
        "liblumit_ofx_testplug.so"
    }
}

fn test_plugin() -> Option<PathBuf> {
    let name = test_plugin_file_name();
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

fn a_bundle_in(root: &Path) -> Option<PathBuf> {
    let source = test_plugin()?;
    let dir = root
        .join("Test.ofx.bundle")
        .join("Contents")
        .join(BUNDLE_ARCH_DIR);
    std::fs::create_dir_all(&dir).ok()?;
    let binary = dir.join("test.ofx");
    std::fs::copy(&source, &binary).ok()?;
    Some(binary)
}

fn skipped(test: &str) {
    eprintln!(
        "{test}: skipped — {} was not found in the target directory. \
         Build it first: cargo build -p lumit-ofx-testplug",
        test_plugin_file_name()
    );
}

fn a_broker(root: &Path, env: &[(&str, &str)]) -> Option<(Broker, u32)> {
    let binary = a_bundle_in(root)?;
    let mut config = BrokerConfig::new(binary, FRAME);
    // The shipped deadlines are ten seconds and two (docs/12 §2.3). A test that
    // waited them out three times over would take a minute; these are the same
    // numbers a quirks-table entry writes, which is the point — the override is
    // the mechanism, not a test hook.
    config.quirks.render_timeout = Duration::from_millis(400);
    config.quirks.control_timeout = Duration::from_secs(5);
    config.quirks.warm_up_timeout = Duration::from_secs(2);
    config.exe = Some(PathBuf::from(env!("CARGO_BIN_EXE_lumit-ofx-broker")));
    config.env = env
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect();

    let mut broker = Broker::spawn(config).expect("a broker");
    broker.describe().expect("a description");
    let index = broker
        .descriptors()
        .iter()
        .position(|descriptor| descriptor.identifier == PASSTHROUGH)
        .expect("the passthrough plugin");
    Some((broker, index as u32))
}

fn a_flat_frame(value: f32) -> Frame16 {
    let pixels = vec![value; FRAME.0 * FRAME.1 * 4];
    Frame16::from_f32(FRAME.0, FRAME.1, &pixels).expect("a frame")
}

fn first(frame: &Frame16) -> f32 {
    frame.pixel(0, 0)[0]
}

#[test]
fn a_crash_on_a_frame_restarts_the_broker_and_the_session_carries_on() {
    let Ok(root) = tempfile::tempdir() else {
        return;
    };
    let Some((mut broker, plugin)) =
        a_broker(root.path(), &[("LUMIT_TESTPLUG_CRASH_ON_FRAME", "100")])
    else {
        skipped("a_crash_on_a_frame_restarts_the_broker_and_the_session_carries_on");
        return;
    };
    let instance = broker
        .create_instance(plugin, Context::Filter, ParamSnapshot::new())
        .expect("an instance");

    let source = a_flat_frame(0.25);
    let request = RenderRequest::filter(100.0, source.clone());
    let rendered = broker
        .render(instance, &request, &|_, _| None)
        .expect("a frame back");

    assert!(rendered.errored, "the dead frame must say so");
    assert_eq!(
        first(&rendered.frame),
        first(&source),
        "a dead render answers with its own input"
    );
    assert!(!broker.is_disabled(), "one crash is not three");
    assert!(
        broker.restarts() >= 1,
        "the broker must have been restarted"
    );

    let next = RenderRequest::filter(101.0, a_flat_frame(0.5));
    let rendered = broker
        .render(instance, &next, &|_, _| None)
        .expect("a frame back");
    assert!(!rendered.errored, "the frame after the crash is a real one");
    assert!((first(&rendered.frame) - 0.5).abs() < 1e-2);
}

#[test]
fn a_hang_trips_the_deadline_and_the_third_strike_disables_the_plugin() {
    let Ok(root) = tempfile::tempdir() else {
        return;
    };
    let Some((mut broker, plugin)) = a_broker(root.path(), &[("LUMIT_TESTPLUG_HANG", "1")]) else {
        skipped("a_hang_trips_the_deadline_and_the_third_strike_disables_the_plugin");
        return;
    };
    let instance = broker
        .create_instance(plugin, Context::Filter, ParamSnapshot::new())
        .expect("an instance");

    let source = a_flat_frame(0.75);
    for attempt in 1..=3 {
        broker
            .set_params(instance, ParamSnapshot::new())
            .expect("the values went across");
        let request = RenderRequest::filter(f64::from(attempt), source.clone());
        let rendered = broker
            .render(instance, &request, &|_, _| None)
            .expect("a frame back");
        assert!(rendered.errored, "a render that never came back is errored");
        assert_eq!(first(&rendered.frame), first(&source));
    }

    assert!(
        broker.is_disabled(),
        "three consecutive failures put the plugin away for the session"
    );
    let restarts = broker.restarts();
    let rendered = broker
        .render(
            instance,
            &RenderRequest::filter(4.0, source.clone()),
            &|_, _| None,
        )
        .expect("a frame back");
    assert!(rendered.errored);
    assert_eq!(
        broker.restarts(),
        restarts,
        "a disabled plugin is not retried"
    );
}

/// The frames either side travel **with** the frame, not after it: the engine
/// decodes a temporal effect's neighbours beside the frame in hand, and they
/// go into the same shipment as it. A motion blur that fetches `t ± 1` inside
/// its render then finds them in hand, and nothing crosses the pipe mid-render.
/// Without them the plugin was handed the frame in hand for every other time,
/// and a motion blur compared a frame with itself.
#[test]
fn neighbours_shipped_with_the_frame_reach_the_plugin_without_a_prefetch() {
    let Ok(root) = tempfile::tempdir() else {
        return;
    };
    let Some((mut broker, plugin)) = a_broker(root.path(), &[("LUMIT_TESTPLUG_TEMPORAL", "5")])
    else {
        skipped("neighbours_shipped_with_the_frame_reach_the_plugin_without_a_prefetch");
        return;
    };
    let instance = broker
        .create_instance(plugin, Context::Filter, ParamSnapshot::new())
        .expect("an instance");

    let value_at = |time: f64| (time / 100.0) as f32;
    let mut request = RenderRequest::filter(20.0, a_flat_frame(value_at(20.0)));
    request.neighbours = (-5..=5)
        .filter(|offset| *offset != 0)
        .map(|offset| (offset, a_flat_frame(value_at(20.0 + f64::from(offset)))))
        .collect();
    let rendered = broker
        .render(instance, &request, &|_, _| None)
        .expect("a frame back");

    assert!(!rendered.errored, "{:?}", rendered.error);
    assert_eq!(
        broker.shipments(),
        0,
        "the neighbours came with the frame, so no prefetch went out"
    );
    assert!(
        (first(&rendered.frame) - 0.20).abs() < 1e-2,
        "expected the mean of the frame and its ten neighbours, got {}",
        first(&rendered.frame)
    );
}

#[test]
fn a_frame_crosses_the_ring_unchanged() {
    let Ok(root) = tempfile::tempdir() else {
        return;
    };
    let path = root.path().join("ring");
    let mut written = Ring::create(&path, FRAME.0, FRAME.1).expect("a ring");
    assert!(
        written.slots() >= 3,
        "the note's triple buffering is the floor"
    );

    let pixels: Vec<f32> = (0..FRAME.0 * FRAME.1 * 4)
        .map(|index| index as f32 / 64.0)
        .collect();
    let frame = Frame16::from_f32(FRAME.0, FRAME.1, &pixels).expect("a frame");
    let bounds = RectI::sized(FRAME.0 as i32, FRAME.1 as i32);

    let header = written
        .write_frame(2, &frame, bounds, true)
        .expect("written");
    assert_eq!(header.bounds, bounds);
    assert!(header.premultiplied);

    let read = Ring::open(written.spec()).expect("the same ring");
    let (seen, back) = read.read_frame(2).expect("read back");
    assert_eq!(seen, header, "the header crosses whole");
    assert_eq!(back, frame, "and so do the pixels");

    assert!(read.read_frame(1).is_err());
}

#[test]
fn a_broker_that_speaks_another_protocol_is_refused() {
    let Ok(root) = tempfile::tempdir() else {
        return;
    };
    let Some(binary) = a_bundle_in(root.path()) else {
        skipped("a_broker_that_speaks_another_protocol_is_refused");
        return;
    };
    let mut config = BrokerConfig::new(binary, FRAME);
    config.exe = Some(PathBuf::from(env!("CARGO_BIN_EXE_lumit-ofx-broker")));
    config.env = vec![("LUMIT_OFX_BROKER_PROTOCOL".to_owned(), "99".to_owned())];

    match Broker::spawn(config) {
        Err(BrokerError::ProtocolMismatch { theirs, ours }) => {
            assert_eq!(theirs, 99);
            assert_eq!(ours, lumit_ofx::ipc::proto::PROTOCOL_VERSION);
        }
        Err(other) => panic!("expected a version refusal, got {other}"),
        Ok(_) => panic!("a broker of another version must be refused, not believed"),
    }
}

#[test]
fn a_plugin_that_will_not_stop_talking_does_not_fill_the_host() {
    let Ok(root) = tempfile::tempdir() else {
        return;
    };
    let Some((mut broker, plugin)) =
        a_broker(root.path(), &[("LUMIT_TESTPLUG_MESSAGE_SPAM", "500")])
    else {
        skipped("a_plugin_that_will_not_stop_talking_does_not_fill_the_host");
        return;
    };
    let instance = broker
        .create_instance(plugin, Context::Filter, ParamSnapshot::new())
        .expect("an instance");

    let source = a_flat_frame(0.5);
    let rendered = broker
        .render(
            instance,
            &RenderRequest::filter(1.0, source.clone()),
            &|_, _| None,
        )
        .expect("a frame back");

    assert!(!rendered.errored);
    assert!((first(&rendered.frame) - 0.5).abs() < 1e-2);
    assert!(
        broker.notes().len() <= lumit_ofx::ipc::broker::MAX_NOTES,
        "the host keeps the last few messages, not all of them"
    );
    assert!(
        !broker.notes().is_empty(),
        "and it does keep some: the message suite has to carry"
    );
}

#[test]
fn a_plugin_question_waits_for_the_host_answer() {
    let Ok(root) = tempfile::tempdir() else {
        return;
    };
    let Some((mut broker, plugin)) = a_broker(root.path(), &[("LUMIT_TESTPLUG_ASK", "1")]) else {
        skipped("a_plugin_question_waits_for_the_host_answer");
        return;
    };
    lumit_ofx::suites::message::ask_with(|question| {
        (question.text == "Go on?" && !question.plugin.is_empty())
            .then_some(lumit_ofx::suites::message::Reply::Yes)
    });
    let instance = broker
        .create_instance(plugin, Context::Filter, ParamSnapshot::new())
        .expect("an instance");

    let rendered = broker
        .render(
            instance,
            &RenderRequest::filter(1.0, a_flat_frame(0.5)),
            &|_, _| None,
        )
        .expect("a frame back");

    assert!(!rendered.errored, "{:?}", rendered.error);
    assert!(
        broker.notes().iter().any(|(_, text)| text == "answered 12"),
        "{:?}",
        broker.notes()
    );
}

#[test]
fn a_press_comes_back_with_what_the_plugin_wrote() {
    let root = tempfile::tempdir().expect("a temp dir");
    let Some((mut broker, _)) = a_broker(root.path(), &[]) else {
        skipped("a_press_comes_back_with_what_the_plugin_wrote");
        return;
    };
    let plugin = broker
        .descriptors()
        .iter()
        .position(|descriptor| descriptor.identifier == "com.lumitlab.testplug")
        .expect("the test plugin");
    let instance = broker
        .create_instance(plugin as u32, Context::Filter, ParamSnapshot::new())
        .expect("an instance");

    let params = broker
        .press(instance, "trigger", 0.0, &a_flat_frame(0.5))
        .expect("the press came back")
        .params;
    assert_eq!(
        params.get("gain"),
        Some(&PropValue::double(lumit_ofx_testplug::TRIGGERED_GAIN))
    );
    assert_eq!(
        params.get("vendorBlob"),
        Some(&PropValue::String(vec![
            lumit_ofx_testplug::TRIGGERED_BLOB.to_owned()
        ]))
    );
    assert_eq!(
        broker.strikes(),
        0,
        "a press that came back is not a strike"
    );
}

/// The ring is built for the scan's frame size. A bigger frame regrows it
/// before the render rather than failing with "does not fit a ring slot",
/// which is what a 3840 by 1620 clip in a 1080p comp reported.
#[test]
fn a_frame_bigger_than_the_ring_regrows_it() {
    let Ok(root) = tempfile::tempdir() else {
        return;
    };
    let Some((mut broker, plugin)) = a_broker(root.path(), &[]) else {
        skipped("a_frame_bigger_than_the_ring_regrows_it");
        return;
    };
    let instance = broker
        .create_instance(plugin, Context::Filter, ParamSnapshot::new())
        .expect("an instance");

    let (width, height) = (FRAME.0 * 4, FRAME.1 * 3);
    let pixels = vec![0.5_f32; width * height * 4];
    let big = Frame16::from_f32(width, height, &pixels).expect("a frame");
    let rendered = broker
        .render(instance, &RenderRequest::filter(0.0, big), &|_, _| None)
        .expect("the ring grew to fit");
    assert!(!rendered.errored, "{:?}", rendered.error);
    assert_eq!(rendered.frame.width(), width);
    assert!((first(&rendered.frame) - 0.5).abs() < 1e-2);

    let rendered = broker
        .render(
            instance,
            &RenderRequest::filter(1.0, a_flat_frame(0.25)),
            &|_, _| None,
        )
        .expect("a frame back");
    assert!(!rendered.errored, "{:?}", rendered.error);
    assert!((first(&rendered.frame) - 0.25).abs() < 1e-2);
}

/// A broker started without a credential on its standard input refuses to go on
/// — it does not fall back to an unauthenticated session.
///
/// This is the case that matters most, because it is the one a mistake would
/// quietly re-introduce: if a missing credential meant "carry on anyway", every
/// protection the handshake buys would be one refactor from being optional.
#[test]
fn a_broker_with_no_credential_does_not_start() {
    let Ok(root) = tempfile::tempdir() else {
        return;
    };
    let Some(binary) = a_bundle_in(root.path()) else {
        skipped("a_broker_with_no_credential_does_not_start");
        return;
    };

    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_lumit-ofx-broker"))
        .arg(&binary)
        .arg("lumit-ofx-nobody-is-listening.sock")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("the broker starts");
    let status = child.wait().expect("the broker exits");
    assert!(
        !status.success(),
        "a broker with no credential must refuse rather than serve"
    );
}

/// The test plugin's gain drawn on the graphics card comes back as the CPU
/// draws it, through CUDA and through OpenCL. The plugin is told the card is
/// `needed`, so it refuses the CPU and a frame that came back was the card's.
/// Each API this machine cannot open is skipped, which on CI is both.
#[test]
fn a_frame_drawn_on_the_graphics_card_matches_the_cpu() {
    let name = "a_frame_drawn_on_the_graphics_card_matches_the_cpu";
    let pixels: Vec<f32> = (0..FRAME.0 * FRAME.1 * 4)
        .map(|index| index as f32 / 256.0)
        .collect();
    let source = Frame16::from_f32(FRAME.0, FRAME.1, &pixels).expect("a frame");
    let mut params = ParamSnapshot::new();
    params.set("gain", PropValue::double(1.5));
    let render = |env: &[(&str, &str)]| {
        let root = tempfile::tempdir().expect("a temp dir");
        let (mut broker, _) = a_broker(root.path(), env)?;
        let plugin = broker
            .descriptors()
            .iter()
            .position(|descriptor| descriptor.identifier == "com.lumitlab.testplug")
            .expect("the test plugin");
        let instance = broker
            .create_instance(plugin as u32, Context::Filter, params.clone())
            .expect("an instance");
        let request = RenderRequest::filter(0.0, source.clone());
        Some(
            broker
                .render(instance, &request, &|_, _| None)
                .expect("a frame back"),
        )
    };

    let Some(cpu) = render(&[(lumit_ofx::gpu::GPU_ENV, "0")]) else {
        skipped(name);
        return;
    };
    assert!(!cpu.errored, "the CPU frame: {:?}", cpu.error);
    for api in ["cuda", "opencl"] {
        let gpu = render(&[
            (lumit_ofx_testplug::gpu::GPU_ENV, "needed"),
            (lumit_ofx::gpu::GPU_ENV, api),
        ])
        .expect("a broker");
        if gpu.path.is_none() {
            eprintln!("{name}: skipped {api}, which this machine cannot open");
            continue;
        }
        assert!(!gpu.errored, "the {api} frame: {:?}", gpu.error);
        for y in 0..FRAME.1 {
            for x in 0..FRAME.0 {
                let (on_card, on_cpu) = (gpu.frame.pixel(x, y), cpu.frame.pixel(x, y));
                for channel in 0..4 {
                    assert!(
                        (on_card[channel] - on_cpu[channel]).abs() < 1e-3,
                        "{api} at {x},{y}: {on_card:?} against {on_cpu:?}"
                    );
                }
            }
        }
    }
}

static STOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[test]
fn a_cancelled_frame_stops_a_plugin_that_polls_abort() {
    let root = tempfile::tempdir().expect("a temp dir");
    let Some((mut broker, plugin)) = a_broker(root.path(), &[("LUMIT_TESTPLUG_HANG", "1")]) else {
        skipped("a_cancelled_frame_stops_a_plugin_that_polls_abort");
        return;
    };
    let instance = broker
        .create_instance(plugin, Context::Filter, ParamSnapshot::new())
        .expect("an instance");

    let cancel = std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(200));
        STOP.store(true, std::sync::atomic::Ordering::SeqCst);
    });
    let before = lumit_core::fx::points::stepped::stop_when(Some(|| {
        STOP.load(std::sync::atomic::Ordering::SeqCst)
    }));
    let started = std::time::Instant::now();
    let rendered = broker
        .render(
            instance,
            &RenderRequest::filter(0.0, a_flat_frame(0.5)),
            &|_, _| None,
        )
        .expect("a frame back");
    let took = started.elapsed();
    lumit_core::fx::points::stepped::stop_when(before);
    cancel.join().expect("the cancel");

    assert_eq!(
        rendered.error.as_deref(),
        Some(lumit_core::fx::registry::STOPPED),
        "a cancelled frame is not a failure, and is not kept"
    );
    assert!(took < Duration::from_millis(1500), "it stopped in {took:?}");
    assert_eq!(broker.strikes(), 0);
}

#[test]
fn a_parked_broker_wakes_for_its_next_frame_and_renders_as_before() {
    let Ok(root) = tempfile::tempdir() else {
        return;
    };
    let Some((mut broker, plugin)) = a_broker(root.path(), &[]) else {
        skipped("a_parked_broker_wakes_for_its_next_frame_and_renders_as_before");
        return;
    };
    let instance = broker
        .create_instance(plugin, Context::Filter, ParamSnapshot::new())
        .expect("an instance");
    let before = broker
        .render(
            instance,
            &RenderRequest::filter(1.0, a_flat_frame(0.5)),
            &|_, _| None,
        )
        .expect("a frame back");
    assert!(!before.errored);

    broker.park();
    assert!(broker.is_parked(), "no process while parked");
    assert!(!broker.descriptors().is_empty(), "the description stays");

    let after = broker
        .render(
            instance,
            &RenderRequest::filter(2.0, a_flat_frame(0.5)),
            &|_, _| None,
        )
        .expect("a frame back");
    assert!(!after.errored, "the woken broker renders for real");
    assert!((first(&after.frame) - 0.5).abs() < 1e-2);
    assert!(!broker.is_parked(), "awake after the frame");
    assert_eq!(broker.restarts(), 0, "waking is not a restart");
    assert_eq!(broker.strikes(), 0, "nor a failure");

    broker.park();
    broker.destroy(instance).expect("destroyed");
    assert!(broker.is_parked(), "destroying did not wake it");
}

#[test]
fn a_bundle_described_in_parts_says_what_one_process_says() {
    let Ok(root) = tempfile::tempdir() else {
        return;
    };
    let Some((alone, _)) = a_broker(root.path(), &[]) else {
        skipped("a_bundle_described_in_parts_says_what_one_process_says");
        return;
    };
    let binary = root
        .path()
        .join("Test.ofx.bundle")
        .join("Contents")
        .join(BUNDLE_ARCH_DIR)
        .join("test.ofx");
    for (part, processes) in [(1, 1), (1, 3), (3, 2)] {
        let mut config = BrokerConfig::new(binary.clone(), FRAME);
        config.exe = Some(PathBuf::from(env!("CARGO_BIN_EXE_lumit-ofx-broker")));
        config.env = Vec::new();
        config.sharing.part = part;
        config.sharing.processes = processes;
        config.sharing.worth = Duration::ZERO;
        let mut shared = Broker::spawn(config).expect("a broker");
        shared.describe().expect("a description");
        assert_eq!(
            format!("{:?}", shared.descriptors()),
            format!("{:?}", alone.descriptors())
        );
        assert_eq!(shared.refused(), alone.refused());
        assert_eq!(shared.restarts(), 0);

        let (index, _) = shared
            .descriptors()
            .iter()
            .enumerate()
            .find(|(_, plugin)| plugin.identifier == PASSTHROUGH)
            .unwrap();
        shared.park();
        let instance = shared
            .create_instance(index as u32, Context::Filter, ParamSnapshot::new())
            .expect("an instance of a plugin the woken broker never described");
        let frame = shared
            .render(
                instance,
                &RenderRequest::filter(1.0, a_flat_frame(0.5)),
                &|_, _| None,
            )
            .expect("a frame back");
        assert!(!frame.errored, "{:?}", frame.error);
        assert!((first(&frame.frame) - 0.5).abs() < 1e-2);
    }
}
