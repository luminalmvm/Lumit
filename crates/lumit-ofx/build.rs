//! Compiles the one piece of C in the workspace: the four parameter-suite
//! entry points that are C-variadic in the OFX header
//! (`src/suites/variadic.c`, and the note at the top of it says why).

use std::path::{Path, PathBuf};

fn files(at: &Path, found: &mut Vec<PathBuf>) {
    let tests = at.file_stem().is_some_and(|name| name == "tests");
    if tests || !at.exists() {
        return;
    }
    match std::fs::read_dir(at) {
        Ok(entries) => entries
            .flatten()
            .for_each(|entry| files(&entry.path(), found)),
        Err(_) => found.push(at.to_owned()),
    }
}

fn name_the_host() {
    let mut found = Vec::new();
    for root in ["src", "quirks.json", "../lumit-ofx-broker/src"] {
        println!("cargo:rerun-if-changed={root}");
        files(Path::new(root), &mut found);
    }
    let mut parts: Vec<(String, Vec<u8>)> = found
        .iter()
        .map(|file| {
            let name = file.to_string_lossy().replace('\\', "/");
            let mut text = std::fs::read(file).unwrap_or_default();
            text.retain(|byte| *byte != b'\r');
            (name, text)
        })
        .collect();
    parts.sort();
    let hash = parts
        .iter()
        .flat_map(|(name, text)| name.bytes().chain([0]).chain(text.iter().copied()))
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    println!("cargo:rustc-env=LUMIT_OFX_HOST={hash:016x}");
}

fn main() {
    name_the_host();
    // The browser build hosts no plugins, so it has no C to call.
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32") {
        return;
    }
    cc::Build::new()
        .file("src/suites/variadic.c")
        .warnings(true)
        .compile("lumit_ofx_variadic");
}
