//! The Addons page's whole surface across the seam: what is installed, what
//! the runtime is doing, and the three gestures that change either
//! (docs/impl/addons.md §5).
//!
//! # In plain terms
//!
//! The download belongs to Dart, which already streams a file to disk, shows a
//! bar and checks a digest. Everything after that belongs here: the manifest is
//! judged, the files are unpacked into a folder of their own and renamed into
//! place, and the folder is the only record of what is installed.
//!
//! **Nothing here does any work of its own.** Every function turns one
//! `lumit_ml` answer into a flat struct or a typed refusal, so the page reads
//! fields rather than unwrapping a shape, and a failure crosses as a
//! `BridgeError` variant the panel has a sentence for.

use flutter_rust_bridge::frb;
use lumit_ml::{error::MlError, store};

use crate::api::BridgeError;

/// Which of the three things an addon is.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeAddonKind {
    /// ONNX Runtime and its provider libraries. Exactly one may be installed.
    Runtime,
    /// One analysis model, with its licence and its tensor contract.
    Model,
    Program,
}

/// One installed addon, as the page's row draws it.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeAddon {
    /// Its folder name, and what [`addon_remove`] takes.
    pub id: String,
    pub kind: BridgeAddonKind,
    /// What the row is titled.
    pub name: String,
    /// The addon's own version, beside the name.
    pub version: String,
    /// One line saying what it does.
    pub summary: String,
    /// An SPDX expression or a short name; shown with [`BridgeAddon::licence_url`].
    pub licence: String,
    pub licence_url: String,
    /// What the download was, in bytes, for the size on the description line.
    pub size_bytes: u64,
    /// `synthesis`, `depth`, `matte` or `segmentation`, and empty for the
    /// runtime. A word the engine sends, so it has an `engine_labels` entry.
    pub task: String,
    /// A file the manifest lists is missing or the wrong size. The row stays,
    /// marked, because the fix is to install it again.
    pub broken: bool,
    pub runtime_manifest: Option<String>,
    pub devices: Vec<String>,
}

/// What the runtime row says.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeRuntimeState {
    /// Nothing is installed. Every model row's button reads "Needs the
    /// runtime" until this changes.
    Missing,
    /// The folder is there and nothing has asked for it yet.
    Present,
    /// The library has loaded since Lumit started.
    Loaded,
    /// The library was asked and refused; see [`BridgeRuntimeStatus::detail`].
    Failed,
}

/// The runtime row's whole reading, in one crossing.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeRuntimeStatus {
    pub state: BridgeRuntimeState,
    pub nvidia: bool,
    /// Which execution provider a session tries first: `DirectML`, `CoreML`
    /// or `CPU`. Empty until the library has loaded.
    pub provider: String,
    /// What the installed runtime addon pins itself at. Empty until then.
    pub version: String,
    /// The library's own sentence when it would not load, untranslated, and
    /// marked as its own words where it is shown. Empty otherwise.
    pub detail: String,
}

/// Where addons live, so Dart and Rust cannot disagree about the folder.
/// `None` only when the platform has no home directory.
#[frb(sync)]
#[must_use]
pub fn addons_dir() -> Option<String> {
    store::dir().map(|dir| dir.to_string_lossy().into_owned())
}

/// Every installed addon, by id, with the staging leftovers of a build that
/// died halfway swept on the way past.
#[frb(sync)]
#[must_use]
pub fn addon_list() -> Vec<BridgeAddon> {
    store::scan().into_iter().map(flatten).collect()
}

/// Whether this build would take a manifest at all. The catalogue is read from
/// the web and moves faster than a release, so it can offer a pack this build
/// has no code for. The page leaves those out rather than download one and
/// have the install refused.
#[frb(sync)]
#[must_use]
pub fn addon_accepts(manifest: String) -> bool {
    lumit_ml::manifest::parse(&manifest).is_ok()
}

/// Bytes free on the disk addons are kept on, or `None` when it will not say,
/// so a download that cannot fit is turned down before it starts.
#[must_use]
pub fn addon_space() -> Option<u64> {
    crate::framecache::disk::free_bytes(&store::dir()?)
}

/// Install an addon from its manifest and the files Dart fetched and verified,
/// one file per download of this platform's block, in the manifest's order.
///
/// Deliberately not `#[frb(sync)]`: unpacking the largest pack is a couple of
/// seconds, so it rides the frb worker pool the way `rescan_plugins` does
/// rather than holding the interface thread.
///
/// # Errors
///
/// [`BridgeError::AddonBusy`] while another install is running, and
/// [`BridgeError::AddonInvalid`] with the engine's own sentence for a manifest
/// this build will not take, a file that is not the size the manifest says, or
/// a download the unpack could not finish.
pub fn addon_install(manifest: String, files: Vec<String>) -> Result<(), BridgeError> {
    let paths: Vec<std::path::PathBuf> = files.into_iter().map(Into::into).collect();
    let id = lumit_ml::manifest::parse(&manifest).map_err(refusal)?.id;
    super::blender::changing(&id, || {
        store::install(&manifest, &paths)
            .map(|_| ())
            .map_err(refusal)
    })
}

/// Delete an addon's folder. The row goes; nothing else is touched.
///
/// # Errors
///
/// [`BridgeError::AddonMissing`] when nothing of that id is installed, and
/// [`BridgeError::AddonInvalid`] when the folder will not delete.
#[frb(sync)]
pub fn addon_remove(id: String) -> Result<(), BridgeError> {
    super::blender::changing(&id, || store::remove(&id).map_err(refusal))
}

/// What the runtime row reads right now, without asking the library for
/// anything.
#[frb(sync)]
#[must_use]
pub fn addon_runtime() -> BridgeRuntimeStatus {
    flatten_runtime(&lumit_ml::runtime::status())
}

#[frb(sync)]
pub fn addon_set_device(name: String) {
    lumit_ml::runtime::set_preference(&name);
}

/// One installed addon, flattened.
fn flatten(installed: store::Installed) -> BridgeAddon {
    let manifest = installed.manifest;
    let program = manifest.kind == lumit_ml::manifest::Kind::Program;
    let on_disk = manifest.platform().filter(|_| program);
    let on_disk = on_disk.and_then(|platform| platform.installed_bytes);
    BridgeAddon {
        runtime_manifest: (manifest.kind == lumit_ml::manifest::Kind::Runtime)
            .then(|| serde_json::to_string(&manifest).ok())
            .flatten(),
        devices: if manifest.kind == lumit_ml::manifest::Kind::Runtime && !installed.broken {
            lumit_ml::runtime::devices(&manifest)
        } else {
            Vec::new()
        },
        id: manifest.id,
        kind: match manifest.kind {
            lumit_ml::manifest::Kind::Runtime => BridgeAddonKind::Runtime,
            lumit_ml::manifest::Kind::Model => BridgeAddonKind::Model,
            lumit_ml::manifest::Kind::Program => BridgeAddonKind::Program,
        },
        name: manifest.name,
        version: manifest.version,
        summary: manifest.summary,
        licence: manifest.licence,
        licence_url: manifest.licence_url,
        size_bytes: on_disk.unwrap_or(manifest.size),
        task: manifest
            .model
            .map(|model| model.task.to_string())
            .unwrap_or_else(|| if program { "files" } else { "" }.into()),
        broken: installed.broken,
    }
}

/// The runtime's own status, flattened.
fn flatten_runtime(status: &lumit_ml::runtime::RuntimeStatus) -> BridgeRuntimeStatus {
    let (state, provider, version, detail) = match status {
        lumit_ml::runtime::RuntimeStatus::Missing => (BridgeRuntimeState::Missing, "", "", ""),
        lumit_ml::runtime::RuntimeStatus::Present => (BridgeRuntimeState::Present, "", "", ""),
        lumit_ml::runtime::RuntimeStatus::Loaded { provider, version } => (
            BridgeRuntimeState::Loaded,
            provider.as_str(),
            version.as_str(),
            "",
        ),
        lumit_ml::runtime::RuntimeStatus::Failed { detail } => {
            (BridgeRuntimeState::Failed, "", "", detail.as_str())
        }
    };
    BridgeRuntimeStatus {
        nvidia: lumit_gpu::adapter_ids().is_some_and(|(vendor, _)| vendor == 0x10de),
        state,
        provider: provider.to_owned(),
        version: version.to_owned(),
        detail: detail.to_owned(),
    }
}

/// Every way the store can refuse, as the one the panel has a sentence for.
fn refusal(why: MlError) -> BridgeError {
    match why {
        MlError::Busy => BridgeError::AddonBusy,
        MlError::NotInstalled
        | MlError::RuntimeMissing
        | MlError::PackMissing(_)
        | MlError::PackUnreadable => BridgeError::AddonMissing,
        other => BridgeError::AddonInvalid(other.to_string()),
    }
}
