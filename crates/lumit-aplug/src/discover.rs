//! Finding the audio plugins installed on this machine, and offering them.
//!
//! # In plain terms
//!
//! Everything else in this crate could host a plugin somebody handed it by
//! path. This is the part that goes looking: it reads the standard CLAP and
//! VST3 folders (and anything `CLAP_PATH` or `VST3_PATH` adds), opens each
//! plugin file it finds, asks every plugin in it to describe itself, and hands
//! back a list plus a report. **One scan, one report, one switched-off list**
//! for both standards.
//! After that a plugin is an effect like any other — it goes in the layer's
//! effect stack, its knobs keyframe, and the Graph panel draws it as a node.
//!
//! Three rules the scan follows, all of them docs/12 §2.6's:
//!
//! * **A file that will not load is a line in a report, never a dialogue.**
//!   Somebody else's installer left a broken file on the machine; that is not
//!   worth interrupting the person for, and it must not cost them the other
//!   plugins in the folder.
//! * **The user's switched-off list is consulted before describe**, not after.
//!   A plugin the user has turned off is never described and never
//!   instantiated, so its code never runs.
//! * **Never on the interface's thread.** Opening a module means running other
//!   people's start-up code. The scan is a plain blocking function; the caller
//!   puts it on a worker.
//!
//! # Two scans, and which one ships
//!
//! [`scan`] opens every module **in this process**. It is the one the tests use
//! and the one a bundle Lumit itself ships would take; it is not the one for
//! third-party code, because a `clap_entry.init` is already somebody else's
//! program running.
//!
//! [`scan_brokered`] is the shipping one (§5): the module is opened, started and
//! enumerated inside a broker process — the **same** broker binary for both
//! standards — and what crosses back is descriptors. A file that kills the
//! process at load costs a report line and nothing else.
//! The two answer with the same [`ScanOutcome`], so nothing downstream can tell
//! which one ran.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError};

use serde::{Deserialize, Serialize};

use crate::abi::AnyModule;
use crate::def::AudioEffectDef;
use crate::describe::{describe_module_except, PluginDescriptor, Refusal};
use crate::ipc::broker::{Broker, BrokerConfig, DisableList};
use crate::schema::{match_name, schema_of};

/// The standard CLAP folders on this platform, plus whatever `CLAP_PATH` adds.
///
/// The Windows two are the ones the standard names — the shared one every
/// installer writes to, and the per-user one that needs no administrator
/// (docs/impl/audio-plugins.md §5).
#[must_use]
pub fn clap_search_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();

    #[cfg(target_os = "windows")]
    {
        if let Some(common) = std::env::var_os("COMMONPROGRAMFILES") {
            paths.push(PathBuf::from(common).join("CLAP"));
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            paths.push(
                PathBuf::from(local)
                    .join("Programs")
                    .join("Common")
                    .join("CLAP"),
            );
        }
    }
    #[cfg(target_os = "macos")]
    {
        paths.push(PathBuf::from("/Library/Audio/Plug-Ins/CLAP"));
        if let Some(home) = std::env::var_os("HOME") {
            paths.push(PathBuf::from(home).join("Library/Audio/Plug-Ins/CLAP"));
        }
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        push_system(&mut paths, "/usr/lib/clap");
        if let Some(home) = std::env::var_os("HOME") {
            paths.push(PathBuf::from(home).join(".clap"));
        }
    }

    if let Some(extra) = std::env::var_os("CLAP_PATH") {
        paths.extend(std::env::split_paths(&extra));
    }
    paths
}

/// The standard VST3 folders on this platform, plus whatever `VST3_PATH` adds.
///
/// The same two shapes as CLAP's — one shared, one per-user — at the locations
/// Steinberg's own module locator uses. `VST3_PATH` is the SDK's own extra-paths
/// variable and is honoured for the same reason `CLAP_PATH` is: a person who
/// keeps plugins somewhere else should not have to move them.
#[must_use]
pub fn vst3_search_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();

    #[cfg(target_os = "windows")]
    {
        if let Some(common) = std::env::var_os("COMMONPROGRAMFILES") {
            paths.push(PathBuf::from(common).join("VST3"));
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            paths.push(
                PathBuf::from(local)
                    .join("Programs")
                    .join("Common")
                    .join("VST3"),
            );
        }
    }
    #[cfg(target_os = "macos")]
    {
        paths.push(PathBuf::from("/Library/Audio/Plug-Ins/VST3"));
        if let Some(home) = std::env::var_os("HOME") {
            paths.push(PathBuf::from(home).join("Library/Audio/Plug-Ins/VST3"));
        }
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        push_system(&mut paths, "/usr/lib/vst3");
        if let Some(home) = std::env::var_os("HOME") {
            paths.push(PathBuf::from(home).join(".vst3"));
        }
    }

    if let Some(extra) = std::env::var_os("VST3_PATH") {
        paths.extend(std::env::split_paths(&extra));
    }
    paths
}

/// A folder under /usr. In the Flatpak, /usr is the runtime's and the
/// machine's own is at /run/host/usr, shared read-only by the manifest.
#[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
fn push_system(paths: &mut Vec<PathBuf>, dir: &str) {
    paths.push(PathBuf::from(dir));
    if Path::new("/.flatpak-info").exists() {
        paths.push(PathBuf::from("/run/host").join(dir.trim_start_matches('/')));
    }
}

/// Every folder a scan looks in: CLAP's, then VST3's.
///
/// One list rather than two calls, because there is one scan. A folder that does
/// not exist costs a failed `read_dir` and nothing else, which is what a machine
/// with only one of the two standards installed pays.
#[must_use]
pub fn search_paths() -> Vec<PathBuf> {
    let mut paths = clap_search_paths();
    paths.extend(vst3_search_paths());
    paths
}

/// The plugin files in one directory, of either standard.
///
/// A `.clap` is a plain shared library on Windows and Linux; on macOS it is a
/// bundle directory whose binary sits at `Contents/MacOS/<name>`, so both shapes
/// are accepted and the directory case is followed one level in.
///
/// A `.vst3` is handed back **as the bundle**, folder and all: which binary
/// inside it belongs to this machine is a question with a platform-shaped
/// answer, and [`crate::vst3::payload`] is the one place that answers it. The
/// bundle is also the thing a person points at, and the key one broker process
/// is kept per.
///
/// Sorted, so two runs discover plugins in the same order — which is what makes
/// an effect list stable between sessions.
#[must_use]
pub fn scan_dir(dir: &Path) -> Vec<PathBuf> {
    modules(&[dir.to_path_buf()], &|| false)
}

fn modules(roots: &[PathBuf], cancelled: &dyn Fn() -> bool) -> Vec<PathBuf> {
    let mut pending: Vec<_> = roots.iter().rev().cloned().collect();
    let mut visited = BTreeSet::new();
    let mut seen = BTreeSet::new();
    let mut found = Vec::new();
    while let Some(directory) = pending.pop() {
        if cancelled() {
            break;
        }
        if !std::fs::canonicalize(&directory).is_ok_and(|path| visited.insert(path)) {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(directory) else {
            continue;
        };
        for entry in entries.flatten() {
            if cancelled() {
                return found;
            }
            let path = entry.path();
            match path.extension().and_then(|ext| ext.to_str()) {
                Some(crate::vst3::BUNDLE_EXTENSION) => add_module(path, &mut seen, &mut found),
                Some("clap") if path.is_file() => add_module(path, &mut seen, &mut found),
                Some("clap") => {
                    let inside = path.join("Contents").join("MacOS");
                    if let Ok(binaries) = std::fs::read_dir(inside) {
                        for binary in binaries.flatten().map(|entry| entry.path()) {
                            if binary.is_file() {
                                add_module(binary, &mut seen, &mut found);
                            }
                        }
                    }
                }
                _ if entry.file_type().is_ok_and(|kind| kind.is_dir()) => pending.push(path),
                _ => {}
            }
        }
    }
    found.sort();
    found
}

fn add_module(path: PathBuf, seen: &mut BTreeSet<PathBuf>, found: &mut Vec<PathBuf>) {
    if std::fs::canonicalize(&path).is_ok_and(|key| seen.insert(key)) {
        found.push(path);
    }
}

#[derive(Debug, Default)]
pub struct ScanOptions {
    pub paths: Vec<PathBuf>,
    /// Plugin identifiers the user has switched off. Consulted before a plugin
    /// is described, so a disabled plugin's code never runs. The same list the
    /// OFX host reads.
    pub disabled: BTreeSet<String>,
}

impl ScanOptions {
    #[must_use]
    pub fn standard() -> Self {
        Self {
            paths: search_paths(),
            disabled: BTreeSet::new(),
        }
    }
}

pub struct DiscoveredPlugin {
    /// The name the catalogue answers to — the standard's prefix and the
    /// plugin's own id: `clap:<id>` or `vst3:<class id>`.
    pub match_name: String,
    pub identifier: String,
    pub label: String,
    pub vendor: String,
    pub module: PathBuf,
    pub def: AudioEffectDef,
}

#[derive(Default)]
pub struct ScanOutcome {
    pub found: Vec<DiscoveredPlugin>,
    pub skipped: Vec<String>,
}

const DESCRIPTOR_REVISION: u32 = 8;

pub type ScanCache = BTreeMap<PathBuf, CachedModule>;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct CachedModule {
    #[serde(default)]
    pub revision: u32,
    /// The file's size and when it was last written, so an update in place is
    /// described again.
    pub stamp: (u64, u64),
    /// What was switched off then. Those plugins were never described, so one
    /// switched back on since sends the module to the broker again.
    pub disabled: BTreeSet<String>,
    pub described: Vec<PluginDescriptor>,
    #[serde(default)]
    pub rejected: Vec<Refusal>,
}

/// A file's size and when it was last written, in nanoseconds. `None` when
/// either cannot be read, which is never cached.
fn stamp_of(binary: &Path) -> Option<(u64, u64)> {
    let payload = (binary.extension().and_then(|ext| ext.to_str())
        == Some(crate::vst3::BUNDLE_EXTENSION))
        .then(|| crate::vst3::payload(binary))
        .flatten();
    let meta = std::fs::metadata(payload.as_deref().unwrap_or(binary)).ok()?;
    let written = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    Some((meta.len(), u64::try_from(written.as_nanos()).ok()?))
}

/// Scan the named directories and describe everything hostable in them.
///
/// Blocking, and not to be called from the interface's thread.
#[must_use]
pub fn scan(options: &ScanOptions) -> ScanOutcome {
    let mut outcome = ScanOutcome::default();
    for dir in &options.paths {
        for binary in scan_dir(dir) {
            scan_module(&binary, options, &mut outcome);
        }
    }
    outcome
}

fn scan_module(binary: &Path, options: &ScanOptions, outcome: &mut ScanOutcome) {
    let module = match AnyModule::open(binary) {
        Ok(module) => module,
        Err(error) => {
            outcome.skipped.push(skip_line(binary, &error.to_string()));
            return;
        }
    };

    // Before describe, not after: a switched-off plugin is never created, so
    // its code never runs.
    let report = describe_module_except(&module, &options.disabled);
    offer(binary, &report.described, &report.rejected, outcome);
}

/// Scan the named directories with every module opened **inside a broker
/// process** — the shipping arrangement (docs/impl/audio-plugins.md §5).
///
/// One broker per plugin file, spawned, asked, and shut down again: the
/// descriptors are cached here and a layer that later wants a live instance gets
/// a broker of its own. A module that will not load, or that takes its process
/// down while loading, is one line in the report and costs the rest of the
/// folder nothing.
///
/// `exe` overrides where the broker executable is, for a test or a build tree.
///
/// Blocking, and not to be called from the interface's thread.
#[must_use]
pub fn scan_brokered(paths: &[PathBuf], disabled: &DisableList, exe: Option<&Path>) -> ScanOutcome {
    scan_brokered_reporting(
        paths,
        disabled,
        exe,
        &mut ScanCache::default(),
        &mut |_, _, _| {},
    )
}

/// [`scan_brokered`], saying which file it is about to open, how many came
/// before it and how many there are, so the splash can name what it is
/// waiting on.
///
/// A module in `cache` is offered from it without a broker, one that describes
/// is added to it, and one no longer in the folders leaves it.
pub fn scan_brokered_reporting(
    paths: &[PathBuf],
    disabled: &DisableList,
    exe: Option<&Path>,
    cache: &mut ScanCache,
    file: &mut dyn FnMut(&Path, usize, usize),
) -> ScanOutcome {
    scan_brokered_controlled(paths, disabled, exe, cache, file, &|| false)
}

pub fn scan_brokered_controlled(
    paths: &[PathBuf],
    disabled: &DisableList,
    exe: Option<&Path>,
    cache: &mut ScanCache,
    file: &mut dyn FnMut(&Path, usize, usize),
    cancelled: &dyn Fn() -> bool,
) -> ScanOutcome {
    let mut outcome = ScanOutcome::default();
    let binaries = modules(paths, cancelled);
    if cancelled() {
        return outcome;
    }
    let total = binaries.len();
    cache.retain(|path, _| binaries.binary_search(path).is_ok());
    let switched_off = disabled
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    for (index, binary) in binaries.into_iter().enumerate() {
        if cancelled() {
            break;
        }
        file(&binary, index, total);
        let stamp = stamp_of(&binary);
        if let Some(cached) = cache.get(&binary).filter(|cached| {
            cached.revision == DESCRIPTOR_REVISION
                && Some(cached.stamp) == stamp && cached.disabled.is_subset(&switched_off)
        }) {
            let described: Vec<PluginDescriptor> = cached
                .described
                .iter()
                .filter(|plugin| !switched_off.contains(&plugin.id))
                .cloned()
                .collect();
            offer(&binary, &described, &cached.rejected, &mut outcome);
            continue;
        }
        let previous = cache.remove(&binary);
        let mut config = BrokerConfig::new(&binary);
        config.disabled = Arc::clone(disabled);
        config.exe = exe.map(Path::to_path_buf);
        // The shipped quirks are keyed by plugin id and a scan does not know
        // one yet, so a describe runs on the defaults. The per-plugin entry
        // is read where it matters — when a layer opens a live instance.
        let mut broker = match Broker::spawn(config) {
            Ok(broker) => broker,
            Err(error) => {
                outcome.skipped.push(skip_line(&binary, &error.to_string()));
                continue;
            }
        };
        if let Err(error) = broker.describe() {
            outcome.skipped.push(skip_line(&binary, &error.to_string()));
            continue;
        }
        let described = broker.descriptors().to_vec();
        let rejected = broker.rejected().to_vec();
        drop(broker);
        offer(&binary, &described, &rejected, &mut outcome);
        if let Some(stamp) = stamp {
            let mut remembered = described;
            if let Some(previous) = previous {
                remembered.extend(
                    previous.described.into_iter().filter(|plugin| switched_off.contains(&plugin.id)),
                );
            }
            cache.insert(
                binary,
                CachedModule {
                    revision: DESCRIPTOR_REVISION,
                    stamp,
                    disabled: switched_off.clone(),
                    described: remembered,
                    rejected,
                },
            );
        }
    }
    outcome
}

/// Turn one module's describe into catalogue entries and report lines.
///
/// Shared by both scans on purpose: the two differ in *where the plugin's code
/// ran*, and in nothing else that anybody downstream can see.
fn offer(
    binary: &Path,
    described: &[PluginDescriptor],
    rejected: &[Refusal],
    outcome: &mut ScanOutcome,
) {
    for refused in rejected {
        outcome.skipped.push(skip_line(
            binary,
            &format!("{}: {}", refused.id, refused.reason),
        ));
    }
    for descriptor in described {
        let schema = match schema_of(descriptor) {
            Ok(schema) => Box::leak(Box::new(schema)),
            Err(error) => {
                outcome
                    .skipped
                    .push(skip_line(binary, &format!("{}: {error}", descriptor.id)));
                continue;
            }
        };
        outcome.found.push(DiscoveredPlugin {
            match_name: match_name(descriptor),
            identifier: descriptor.id.clone(),
            label: descriptor.label.clone(),
            vendor: descriptor.vendor.clone(),
            module: binary.to_path_buf(),
            def: AudioEffectDef::new(descriptor, schema, binary),
        });
    }
}

fn skip_line(binary: &Path, reason: &str) -> String {
    format!("{}: {reason}", binary.display())
}
