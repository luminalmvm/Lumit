#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::time::{Duration, Instant};

use lumit_ofx::bundle::BUNDLE_ARCH_DIR;
use lumit_ofx::discover::{self, ScanOptions, SET_ASIDE_LINE};

#[test]
fn a_bundle_that_never_describes_itself_is_set_aside_at_the_deadline() {
    let name = if cfg!(target_os = "windows") {
        "lumit_ofx_testplug.dll"
    } else if cfg!(target_os = "macos") {
        "liblumit_ofx_testplug.dylib"
    } else {
        "liblumit_ofx_testplug.so"
    };
    let exe = std::env::current_exe().unwrap();
    let Some(plugin) = exe
        .ancestors()
        .skip(1)
        .take(3)
        .flat_map(|dir| [dir.join(name), dir.join("deps").join(name)])
        .find(|candidate| candidate.is_file())
    else {
        eprintln!("skipped: {name} was not found; cargo build -p lumit-ofx-testplug");
        return;
    };
    let root = tempfile::tempdir().unwrap();
    let dir = root
        .path()
        .join("Stuck.ofx.bundle")
        .join("Contents")
        .join(BUNDLE_ARCH_DIR);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(&plugin, dir.join("stuck.ofx")).unwrap();
    std::env::set_var(
        lumit_ofx::ipc::broker::BROKER_EXE_ENV,
        env!("CARGO_BIN_EXE_lumit-ofx-broker"),
    );
    std::env::set_var(lumit_ofx_testplug::hang::DESCRIBE_ENV, "1");
    let options = ScanOptions {
        paths: vec![root.path().to_path_buf()],
        deadline: Duration::from_secs(3),
        ..ScanOptions::standard()
    };
    for _ in 0..2 {
        let started = Instant::now();
        let outcome = discover::scan(&options, &mut |_| true);
        assert!(started.elapsed() < Duration::from_secs(8));
        assert!(outcome.registered.is_empty());
        assert!(outcome
            .skipped
            .iter()
            .any(|line| line.ends_with(SET_ASIDE_LINE)));
    }
}
