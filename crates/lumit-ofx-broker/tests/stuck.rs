#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use lumit_ofx::bundle::BUNDLE_ARCH_DIR;
use lumit_ofx::discover::{self, ScanOptions, ScanOutcome, SET_ASIDE_LINE};
use lumit_ofx_testplug::hang::MARK;

static ONE_SCAN_AT_A_TIME: Mutex<()> = Mutex::new(());

fn alone() -> MutexGuard<'static, ()> {
    let turn = ONE_SCAN_AT_A_TIME
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    std::env::set_var(
        lumit_ofx::ipc::broker::BROKER_EXE_ENV,
        env!("CARGO_BIN_EXE_lumit-ofx-broker"),
    );
    turn
}

fn plugin() -> Option<PathBuf> {
    let name = if cfg!(target_os = "windows") {
        "lumit_ofx_testplug.dll"
    } else if cfg!(target_os = "macos") {
        "liblumit_ofx_testplug.dylib"
    } else {
        "liblumit_ofx_testplug.so"
    };
    let exe = std::env::current_exe().unwrap();
    let found = exe
        .ancestors()
        .skip(1)
        .take(3)
        .flat_map(|dir| [dir.join(name), dir.join("deps").join(name)])
        .find(|candidate| candidate.is_file());
    if found.is_none() {
        eprintln!("skipped: {name} was not found; cargo build -p lumit-ofx-testplug");
    }
    found
}

fn bundle(folder: &Path, name: &str, stuck: bool) -> Option<PathBuf> {
    let dir = folder
        .join(format!("{name}.ofx.bundle"))
        .join("Contents")
        .join(BUNDLE_ARCH_DIR);
    std::fs::create_dir_all(&dir).unwrap();
    let binary = dir.join(format!("{name}.ofx"));
    std::fs::copy(plugin()?, &binary).unwrap();
    if stuck {
        std::fs::write(binary.with_extension(MARK), b"").unwrap();
    }
    Some(binary)
}

fn options(root: &Path, idle: u64, deadline: u64) -> ScanOptions {
    ScanOptions {
        paths: vec![root.to_path_buf()],
        idle: Duration::from_secs(idle),
        deadline: Duration::from_secs(deadline),
        ..ScanOptions::standard()
    }
}

fn set_aside(outcome: &ScanOutcome) -> usize {
    let lines = outcome.skipped.iter();
    lines.filter(|line| line.ends_with(SET_ASIDE_LINE)).count()
}

fn in_two_parts(options: &ScanOptions) -> (Duration, usize, ScanOutcome) {
    let began = Instant::now();
    let (first, late) = discover::start(options, &mut |_| true, &mut |_, _, _| {});
    let opened = began.elapsed();
    let rest = late.finish(&mut |_| true, &mut |_, _, _| {});
    (opened, first.late, rest)
}

#[test]
fn a_bundle_that_never_describes_itself_is_set_aside_at_the_deadline() {
    let _alone = alone();
    let root = tempfile::tempdir().unwrap();
    if bundle(root.path(), "Stuck", true).is_none() {
        return;
    }
    let started = Instant::now();
    let outcome = discover::scan(&options(root.path(), 5, 3), &mut |_| true);
    assert!(started.elapsed() < Duration::from_secs(8));
    assert!(outcome.registered.is_empty());
    assert_eq!(set_aside(&outcome), 1);
}

#[test]
fn a_plugin_that_hangs_once_its_program_runs_is_left_as_soon_as_before() {
    let _alone = alone();
    let root = tempfile::tempdir().unwrap();
    if bundle(root.path(), "Stuck", true).is_none() {
        return;
    }
    let kept = tempfile::tempdir().unwrap();
    discover::remember_empty_bundles_in(kept.path().join("bundles.json"));
    let options = options(root.path(), 2, 60);
    let open = || {
        let began = Instant::now();
        let (outcome, _) = discover::start(&options, &mut |_| true, &mut |_, _, _| {});
        (began.elapsed(), outcome.late)
    };
    let (opened, late) = open();
    assert!(opened < Duration::from_secs(14), "{opened:?}");
    assert_eq!(late, 1);
    let (opened, late) = open();
    assert!(opened < Duration::from_secs(2), "{opened:?}");
    assert_eq!(late, 1);
}

fn program_that_waits_while(blocked: &Path, folder: &Path) -> PathBuf {
    let broker = env!("CARGO_BIN_EXE_lumit-ofx-broker");
    let blocked = blocked.display();
    if cfg!(windows) {
        let file = folder.join("program.cmd");
        let lines = format!(
            "@echo off\r\nif exist \"{blocked}\" (ping -n 60 127.0.0.1 >nul) else (\"{broker}\" %*)\r\n"
        );
        std::fs::write(&file, lines).unwrap();
        return file;
    }
    let file = folder.join("program.sh");
    let lines = format!(
        "#!/bin/sh\nif [ -e \"{blocked}\" ]; then exec sleep 60; fi\nexec \"{broker}\" \"$@\"\n"
    );
    std::fs::write(&file, lines).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    file
}

#[test]
fn a_program_that_never_connects_is_waited_for_at_two_starts_and_comes_back() {
    let _alone = alone();
    let root = tempfile::tempdir().unwrap();
    if bundle(root.path(), "Good", false).is_none() {
        return;
    }
    let kept = tempfile::tempdir().unwrap();
    discover::remember_empty_bundles_in(kept.path().join("bundles.json"));
    let blocked = kept.path().join("blocked");
    std::fs::write(&blocked, b"").unwrap();
    let program = program_that_waits_while(&blocked, kept.path());
    std::env::set_var(lumit_ofx::ipc::broker::BROKER_EXE_ENV, program);

    let wait = Duration::from_secs(3);
    let short = options(root.path(), 1, wait.as_secs());
    let asked_again = ScanOptions {
        again: true,
        ..short.clone()
    };
    in_two_parts(&asked_again);
    for _ in 0..2 {
        let (opened, late, rest) = in_two_parts(&short);
        assert!(opened >= wait, "{opened:?}");
        assert_eq!((late, rest.late), (1, 1));
    }
    let (opened, late, rest) = in_two_parts(&short);
    assert!(opened < Duration::from_secs(1), "{opened:?}");
    assert_eq!((late, rest.late), (1, 1));

    std::fs::remove_file(&blocked).unwrap();
    let options = options(root.path(), 5, 60);
    let (opened, late, rest) = in_two_parts(&options);
    assert!(opened < Duration::from_secs(1), "{opened:?}");
    assert_eq!((late, rest.late), (1, 0), "{:?}", rest.skipped);
    let (_, late, _) = in_two_parts(&options);
    assert_eq!(late, 0);
}

#[test]
fn a_vendor_that_hangs_costs_one_short_wait_and_comes_back() {
    let _alone = alone();
    let root = tempfile::tempdir().unwrap();
    let vendor = root.path().join("Vendor");
    if bundle(&vendor, "Good", false).is_none() {
        return;
    }
    let stuck: Vec<PathBuf> = (0..12)
        .filter_map(|n| bundle(&vendor, &format!("Stuck{n}"), true))
        .collect();
    let kept = tempfile::tempdir().unwrap();
    discover::remember_empty_bundles_in(kept.path().join("bundles.json"));

    let only_the_stuck = |rest: &ScanOutcome| {
        let lines = rest.skipped.iter();
        let aside: Vec<_> = lines.filter(|l| l.ends_with(SET_ASIDE_LINE)).collect();
        assert_eq!(aside.len(), stuck.len(), "{aside:?}");
        assert!(aside.iter().all(|line| line.contains("Stuck")), "{aside:?}");
    };
    let options = options(root.path(), 2, 15);
    let (opened, late, rest) = in_two_parts(&options);
    assert!(opened < Duration::from_secs(20), "{opened:?}");
    assert!(late >= stuck.len(), "{late}");
    only_the_stuck(&rest);

    let (opened, late, rest) = in_two_parts(&options);
    assert!(opened < Duration::from_secs(1), "{opened:?}");
    assert!(late >= stuck.len(), "{late}");
    only_the_stuck(&rest);

    for binary in &stuck {
        std::fs::remove_file(binary.with_extension(MARK)).unwrap();
    }
    let options = self::options(root.path(), 5, 60);
    let (opened, late, rest) = in_two_parts(&options);
    assert!(opened < Duration::from_secs(1), "{opened:?}");
    assert!(late >= stuck.len(), "{late}");
    assert_eq!((rest.late, set_aside(&rest)), (0, 0));
}

#[test]
fn asking_again_gives_every_bundle_a_turn() {
    let _alone = alone();
    let root = tempfile::tempdir().unwrap();
    let vendor = root.path().join("Vendor");
    if bundle(&vendor, "Good", false).is_none() {
        return;
    }
    for n in 0..9 {
        bundle(&vendor, &format!("A{n}"), true);
    }
    let kept = tempfile::tempdir().unwrap();
    discover::remember_empty_bundles_in(kept.path().join("bundles.json"));
    let options = ScanOptions {
        again: true,
        ..options(root.path(), 1, 15)
    };
    let (_, late, rest) = in_two_parts(&options);
    assert_eq!((late, rest.late), (9, 9));
}
