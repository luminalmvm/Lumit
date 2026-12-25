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
use std::time::{Duration, Instant};

use lumit_aplug::def::{BlockJob, BrokerHost};
use lumit_aplug::ipc::proto::Bring;
use lumit_aplug::{
    def::AudioHost, def::InstanceSetup, discover::ask_again, discover::scan_brokered,
    discover::scan_brokered_reporting, discover::ScanCache, ipc::broker::nothing_disabled,
    ipc::broker::Broker, ipc::broker::BrokerConfig, ipc::broker::BrokerError,
    ipc::broker::DisableList, process::ParamEvent, process::INTERLEAVED_LEN, transport::Transport,
};
use lumit_aplug_testplug::{Kind, CRASH_ON_BLOCK_ENV, HANG_ENV, HANG_MARK, PARAM_GAIN, SLOW_ENV};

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
    let architecture = if cfg!(target_os = "macos") {
        "MacOS"
    } else if cfg!(all(target_os = "windows", target_arch = "aarch64")) {
        "arm64-win"
    } else if cfg!(target_os = "windows") {
        "x86_64-win"
    } else if cfg!(target_arch = "aarch64") {
        "aarch64-linux"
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
    config.quirks.block_floor = Duration::from_secs(2);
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

fn plugin_id(kind: Kind) -> String {
    String::from_utf8_lossy(kind.id())
        .trim_end_matches('\0')
        .to_string()
}

fn a_broker(root: &Path, env: &[(&str, &str)], disabled: &DisableList) -> Option<Broker> {
    a_broker_given(root, env, disabled, Duration::from_secs(2))
}

fn a_broker_given(
    root: &Path,
    env: &[(&str, &str)],
    disabled: &DisableList,
    control: Duration,
) -> Option<Broker> {
    let module = a_module_in(root)?;
    let mut config = BrokerConfig::new(module);
    // The shipped floor under a block deadline is one block period, eleven
    // milliseconds. That is too tight to tell a hung plugin from a slow build
    // machine, so the floor is raised — which is exactly what a quirks-table
    // entry writes, and the point: the override is the mechanism, not a test
    // hook. A hang then costs 200 ms three times, and nothing else waits.
    config.quirks.block_floor = Duration::from_millis(200);
    config.quirks.control_timeout = control;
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

fn a_gain_host(broker: Arc<Mutex<Broker>>, gain: f64) -> BrokerHost {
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
        .map(|index| {
            BlockJob::new(
                &input,
                &[],
                Transport::new((index * 512) as i64, 0, 48_000, None),
            )
        })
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
    if a_module_in(root.path()).is_none() {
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
fn modules_that_hang_cost_one_wait_and_are_asked_again_later() {
    let Ok(root) = tempfile::tempdir() else {
        return;
    };
    let Some(source) = built_cdylib() else {
        return skipped("modules_that_hang_cost_one_wait_and_are_asked_again_later");
    };
    for name in ["a.clap", "b.clap", "well.clap"] {
        std::fs::copy(&source, root.path().join(name)).expect("a module");
    }
    let marks = ["a", "b"].map(|name| root.path().join(name).with_extension(HANG_MARK));
    for mark in &marks {
        std::fs::write(mark, "").expect("a mark");
    }
    let paths = [root.path().to_path_buf()];
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_lumit-aplug-broker"));
    let mut cache = ScanCache::default();
    let mut scan = || {
        let began = Instant::now();
        let outcome = scan_brokered_reporting(
            &paths,
            &nothing_disabled(),
            Some(&exe),
            &mut cache,
            &mut |_, _, _| {},
        );
        (outcome, began.elapsed())
    };

    let (first, took) = scan();
    assert_eq!((first.late.len(), first.newly_silent), (2, true));
    assert!(!first.found.is_empty(), "{:?}", first.skipped);
    assert!(
        took < Duration::from_secs(18),
        "one wait, not two: {took:?}"
    );
    let each = first.found.len();

    let (second, took) = scan();
    assert_eq!((second.late.len(), second.newly_silent), (2, false));
    assert_eq!(second.found.len(), each);
    assert!(took < Duration::from_secs(2), "no wait at all: {took:?}");

    for mark in &marks {
        std::fs::remove_file(mark).expect("the mark goes");
    }
    let again = ask_again(&second.late, &nothing_disabled(), Some(&exe), &mut cache);
    assert_eq!((again.late.len(), again.found.len()), (0, each * 2));
    assert!(cache.values().all(|module| !module.silent));
}

#[test]
fn a_switched_off_plugin_is_never_described_in_the_broker_either() {
    let Ok(root) = tempfile::tempdir() else {
        return;
    };
    let disabled: DisableList = Arc::new(Mutex::new([plugin_id(Kind::Gain)].into_iter().collect()));
    let Some(broker) = a_broker(root.path(), &[], &disabled) else {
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
    let broker = Arc::new(Mutex::new(broker));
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

    let held = broker.lock().expect("the broker");
    assert!(!held.is_disabled(), "one crash is not three");
    assert!(held.restarts() >= 1, "the broker must have been restarted");
}

#[test]
fn a_hang_trips_the_deadline_and_the_third_strike_disables_the_plugin() {
    let Ok(root) = tempfile::tempdir() else {
        return;
    };
    let Some(broker) = a_broker(root.path(), &[(HANG_ENV, "1")], &nothing_disabled()) else {
        return skipped("a_hang_trips_the_deadline_and_the_third_strike_disables_the_plugin");
    };
    let broker = Arc::new(Mutex::new(broker));
    let setup = InstanceSetup {
        plugin_id: plugin_id(Kind::Hang),
        ..InstanceSetup::default()
    };
    let host = BrokerHost::open(Arc::clone(&broker), &setup).expect("an instance");

    let (_, failures) = a_batch(&host, 3, 0.75);
    assert!(
        failures.iter().all(Option::is_some),
        "a block that never came back is failed, and the caller ships it dry: \
         {failures:?}"
    );

    let restarts = {
        let held = broker.lock().expect("the broker");
        assert!(
            held.is_disabled(),
            "three consecutive failures put the plugin away for the session"
        );
        held.restarts()
    };

    let (_, again) = a_batch(&host, 2, 0.75);
    assert!(again.iter().all(Option::is_some));
    assert_eq!(
        broker.lock().expect("the broker").restarts(),
        restarts,
        "a disabled plugin is not retried"
    );
}

#[test]
fn an_export_waits_for_a_block_that_playback_would_give_up_on() {
    let Ok(root) = tempfile::tempdir() else {
        return;
    };
    let Some(broker) = a_broker(root.path(), &[(SLOW_ENV, "400")], &nothing_disabled()) else {
        return skipped("an_export_waits_for_a_block_that_playback_would_give_up_on");
    };
    let broker = Arc::new(Mutex::new(broker));
    let lost = |offline: bool| {
        let setup = InstanceSetup {
            plugin_id: plugin_id(Kind::Hang),
            offline,
            ..InstanceSetup::default()
        };
        let host = BrokerHost::open(Arc::clone(&broker), &setup).expect("an instance");
        let (input, mut output) = (a_flat_block(0.25), a_flat_block(0.0));
        (0..3)
            .filter(|index| {
                let at = Transport::new(index * 512, 0, 48_000, None);
                host.process(&input, &mut output, &[], at).is_err()
            })
            .count()
    };
    assert_eq!(lost(true), 0, "an export is not in a hurry");
    assert_eq!(lost(false), 1, "playback is");
}

#[test]
fn a_plugin_slow_to_load_opens_and_comes_back_after_a_crash() {
    let Ok(root) = tempfile::tempdir() else {
        return;
    };
    let Some(broker) = a_broker_given(
        root.path(),
        &[(CRASH_ON_BLOCK_ENV, "1"), (SLOW_ENV, "300")],
        &nothing_disabled(),
        Duration::from_millis(100),
    ) else {
        return skipped("a_plugin_slow_to_load_opens_and_comes_back_after_a_crash");
    };
    let setup = InstanceSetup {
        plugin_id: plugin_id(Kind::Crash),
        ..InstanceSetup::default()
    };
    let host = BrokerHost::open(Arc::new(Mutex::new(broker)), &setup).expect("an instance");
    let (_, failures) = a_batch(&host, 3, 0.25);
    let failed: Vec<bool> = failures.iter().map(Option::is_some).collect();
    assert_eq!(failed, [false, true, false], "{failures:?}");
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
    let broker = Arc::new(Mutex::new(broker));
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
        !broker.lock().expect("the broker").is_disabled(),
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
    let broker = Arc::new(Mutex::new(broker));
    let setup = InstanceSetup {
        plugin_id: crash,
        ..InstanceSetup::default()
    };
    let host = BrokerHost::open(Arc::clone(&broker), &setup).expect("an instance");
    let link = lumit_core::fx::audio_chain::ChainLink {
        processor: Arc::new(lumit_aplug::def::HostedAudio::new(
            Box::new(host),
            Vec::new(),
            48_000,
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

    let held = broker.lock().expect("the broker");
    assert!(!held.is_disabled(), "the session carries on");
    assert!(
        held.restarts() >= 1,
        "and the broker was restarted under it"
    );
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
    let broker = Arc::new(Mutex::new(broker));
    let host = a_gain_host(Arc::clone(&broker), 0.5);

    // Halving is exact in binary, so this is sample for sample and not
    // approximate — which is also what proves the ring, the de-interleave and
    // the re-interleave all put every sample back where it came from.
    let input: Vec<f32> = (0..INTERLEAVED_LEN)
        .map(|index| index as f32 / INTERLEAVED_LEN as f32)
        .collect();
    let mut output = vec![0.0f32; INTERLEAVED_LEN];
    host.process(&input, &mut output, &[], Transport::new(0, 0, 48_000, None))
        .expect("a block");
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

#[test]
fn a_plugin_whose_delay_changes_asks_to_be_opened_again() {
    let folder = tempfile::tempdir().expect("a folder");
    let Some(broker) = a_broker(folder.path(), &[], &nothing_disabled()) else {
        return skipped("a_plugin_whose_delay_changes_asks_to_be_opened_again");
    };
    let broker = Arc::new(Mutex::new(broker));
    let open = |gain: f64| {
        let setup = InstanceSetup {
            plugin_id: plugin_id(Kind::Latency),
            params: vec![(PARAM_GAIN, gain)],
            ..InstanceSetup::default()
        };
        BrokerHost::open(Arc::clone(&broker), &setup).expect("an instance")
    };
    let host = open(1.0);
    let mut out = a_flat_block(0.0);
    let mut play = |value: f64| {
        let events = [ParamEvent {
            time: 0,
            id: PARAM_GAIN,
            value,
        }];
        let at = Transport::new(0, 0, 48_000, None);
        host.process(&a_flat_block(0.5), &mut out, &events, at)
            .expect("one block");
        host.wants_restart()
    };
    assert!(!play(1.0));
    assert!(play(3.0));
    assert_eq!(open(3.0).latency(), 3 * host.latency());
}
