#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use lumit_ofx::bundle::BUNDLE_ARCH_DIR;
use lumit_ofx::discover::{self, ScanOptions};

const FOLDER: &str = "LUMIT_TEST_CARD_FOLDER";
const CARD: &str = "LUMIT_TEST_CARD";
const OPENS: &str = "LUMIT_TEST_CARD_OPENS";
const FILE: &str = "ofx-descriptions-v2.bin";

static NOW: Mutex<Option<&'static str>> = Mutex::new(None);

fn card() -> Option<&'static str> {
    *NOW.lock().unwrap()
}

fn plugin() -> Option<PathBuf> {
    let name = format!(
        "{}lumit_ofx_testplug{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_SUFFIX
    );
    let exe = std::env::current_exe().unwrap();
    exe.ancestors()
        .skip(1)
        .take(3)
        .flat_map(|dir| [dir.join(&name), dir.join("deps").join(&name)])
        .find(|candidate| candidate.is_file())
}

#[test]
fn one_start() {
    let Some(folder) = std::env::var_os(FOLDER).map(PathBuf::from) else {
        return;
    };
    std::env::set_var(
        lumit_ofx::ipc::broker::BROKER_EXE_ENV,
        env!("CARGO_BIN_EXE_lumit-ofx-broker"),
    );
    let name: &'static str = std::env::var(CARD).unwrap().leak();
    lumit_ofx::gpu::set_adapter(card);
    discover::remember_empty_bundles_in(folder.join("bundles.json"));
    let options = ScanOptions {
        paths: vec![folder.join("plugins")],
        idle: Duration::from_secs(60),
        ..ScanOptions::standard()
    };
    let list = folder.join(FILE);
    let names_card = || {
        std::fs::read(&list)
            .is_ok_and(|list| list.windows(name.len()).any(|at| at == name.as_bytes()))
    };
    let another_card = list.exists() && !names_card();
    let opens = Duration::from_millis(std::env::var(OPENS).unwrap().parse().unwrap());
    let opened = std::thread::spawn(move || {
        std::thread::sleep(opens);
        *NOW.lock().unwrap() = Some(name);
    });
    let began = Instant::now();
    let mut gain = None;
    let (first, late) = discover::start(
        &options,
        &mut |def| {
            if def.schema().match_name == "ofx:com.lumitlab.testplug" {
                gain = Some(def);
            }
            true
        },
        &mut |_, _, _| {},
    );
    let took = began.elapsed();
    assert!(late.is_empty());
    let draw = || {
        let effect = gain.unwrap();
        let mut pixels = [0.5; 64];
        effect.apply_cpu(&mut pixels, 4, 4, lumit_core::fx::params::Params::new(&[]));
        effect.last_error().map_or(Ok(pixels), Err)
    };
    let before = another_card.then(draw).and_then(Result::ok);
    opened.join().unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let gives_up = Instant::now() + Duration::from_secs(60);
    while another_card && !names_card() && Instant::now() < gives_up {
        std::thread::sleep(Duration::from_millis(10));
    }
    if let Some(pixels) = before {
        discover::follow_gpu_setting();
        assert_eq!(draw(), Ok(pixels));
    }
    println!("START {} {}", first.registered.len(), took.as_millis());
}

fn start(folder: &Path, card: &str, opens: u64) -> (usize, u128, u64) {
    let out = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "one_start", "--nocapture"])
        .env(lumit_ofx_testplug::gpu::GPU_ENV, "needed")
        .env(FOLDER, folder)
        .env(CARD, card)
        .env(OPENS, opens.to_string())
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let line = text
        .lines()
        .find_map(|line| Some(line.split_once("START ")?.1))
        .unwrap_or_else(|| panic!("{text}\n{}", String::from_utf8_lossy(&out.stderr)));
    let (found, took) = line.split_once(' ').unwrap();
    let kept = std::fs::metadata(folder.join(FILE)).unwrap().len();
    (found.parse().unwrap(), took.trim().parse().unwrap(), kept)
}

#[test]
fn a_known_plugin_does_not_wait_for_the_card_and_another_card_asks_it_again() {
    let Some(plugin) = plugin() else {
        eprintln!("skipped: cargo build -p lumit-ofx-testplug");
        return;
    };
    let folder = tempfile::tempdir().unwrap();
    let dir = folder
        .path()
        .join("plugins/Good.ofx.bundle/Contents")
        .join(BUNDLE_ARCH_DIR);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(plugin, dir.join("Good.ofx")).unwrap();

    let (found, took, kept) = start(folder.path(), "Card A", 1500);
    assert!(found > 0);
    assert!(took >= 1400, "{took}");

    let (again, took, still) = start(folder.path(), "Card A", 3500);
    assert_eq!((again, still), (found, kept));
    assert!(took < 1400, "{took}");

    let (moved, took, emptied) = start(folder.path(), "Card B", 3500);
    assert_eq!(moved, found);
    assert!(took < 1400, "{took}");
    assert!(emptied < kept, "{emptied} {kept}");

    let (last, took, refilled) = start(folder.path(), "Card B", 1500);
    assert_eq!((last, refilled), (found, kept));
    assert!(took >= 1400, "{took}");
}
