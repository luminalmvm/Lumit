//! Loading ONNX Runtime, once, from the folder the user installed it into
//! (docs/impl/addons.md §3).
//!
//! Nothing here is fetched, probed on a timer or loaded at start-up. The
//! library is opened the first time something asks for it and never again,
//! and every failure comes back as a sentence rather than a fault.
//!
//! # Thread role and contract
//!
//! [`load`] runs on whichever thread asked first and every later caller waits
//! behind the same `OnceLock`, so the library is opened exactly once per
//! process (14-ENGINEERING-RULES §1.3). It holds no lock across the load
//! itself, and nothing in Lumit builds a session before it has returned `Ok`:
//! `ort`'s own lazy path looks for the library beside the executable and
//! panics when it is not there (§13).

use std::io::Write;
use std::sync::atomic::{AtomicU8, Ordering};
use std::{
    path::{Path, PathBuf},
    sync::OnceLock,
};

use crate::{error::MlError, manifest::Arch, store};

/// The addon id the runtime is always installed under. Exactly one may be.
pub const RUNTIME_ID: &str = "runtime";

pub const LIBRARY: &str = if cfg!(windows) {
    "onnxruntime.dll"
} else if cfg!(target_os = "macos") {
    "libonnxruntime.dylib"
} else {
    "libonnxruntime.so"
};

pub const CPU: &str = "CPU";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Device {
    Cpu = 1,
    DirectMl,
    CoreMl,
    Cuda,
    Vulkan,
}

impl Device {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Cpu => CPU,
            Self::DirectMl => "DirectML",
            Self::CoreMl => "CoreML",
            Self::Cuda => "CUDA",
            Self::Vulkan => "Vulkan",
        }
    }

    fn discover(dir: &Path) -> Vec<Self> {
        let mut available = Vec::new();
        if dir.join(provider_library("cuda")).is_file() {
            available.push(Self::Cuda);
        }
        if dir.join(provider_library("webgpu")).is_file() {
            available.push(Self::Vulkan);
        }
        if cfg!(windows) && dir.join("DirectML.dll").is_file() {
            available.push(Self::DirectMl);
        }
        if cfg!(target_os = "macos") {
            available.push(Self::CoreMl);
        }
        available.push(Self::Cpu);
        available
    }

    pub(crate) fn requested() -> Result<Option<Self>, MlError> {
        match std::env::var("LUMIT_SPEECH_DEVICE")
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "cuda" => Ok(Some(Self::Cuda)),
            "vulkan" => Ok(Some(Self::Vulkan)),
            "directml" => Ok(Some(Self::DirectMl)),
            "coreml" => Ok(Some(Self::CoreMl)),
            "cpu" => Ok(Some(Self::Cpu)),
            "auto" | "" => Ok(None),
            _ => Err(MlError::Invalid("LUMIT_SPEECH_DEVICE".into())),
        }
    }

    fn candidates<'a>(
        available: &'a [Self],
        speech: Option<&Arch>,
        requested: Option<Self>,
    ) -> impl Iterator<Item = Self> + 'a {
        use Device::{CoreMl, Cpu, Cuda, DirectMl, Vulkan};
        let order: &[Self] = match speech {
            Some(Arch::Diarization) => &[Cuda, Vulkan, Cpu],
            Some(Arch::Cohere { .. }) => &[Cuda, Vulkan, CoreMl, DirectMl, Cpu],
            Some(
                Arch::GigaAm
                | Arch::Nemotron
                | Arch::QwenLarge
                | Arch::QwenSmall
                | Arch::QwenAlign
                | Arch::OmniAlign,
            ) => &[Cuda, Vulkan, CoreMl, Cpu],
            Some(Arch::Parakeet | Arch::Whisper(_)) => &[DirectMl, CoreMl, Cuda, Vulkan, Cpu],
            _ => &[DirectMl, CoreMl, Cpu],
        };
        let preferred = selected(&PREFERENCE)
            .filter(|d| (speech.is_none() || order.contains(d)) && available.contains(d));
        requested
            .into_iter()
            .chain(preferred.filter(|_| requested.is_none()))
            .chain(
                order
                    .iter()
                    .copied()
                    .filter(move |d| requested.is_none() && Some(*d) != preferred),
            )
            .filter(|device| available.contains(device))
    }
}

const DEVICES: [Device; 5] = [
    Device::Cpu,
    Device::DirectMl,
    Device::Vulkan,
    Device::CoreMl,
    Device::Cuda,
];
static PREFERENCE: AtomicU8 = AtomicU8::new(0);
static VISUAL: AtomicU8 = AtomicU8::new(0);
static LAST: AtomicU8 = AtomicU8::new(0);

fn selected(slot: &AtomicU8) -> Option<Device> {
    let code = slot.load(Ordering::Relaxed);
    DEVICES.into_iter().find(|&d| d as u8 == code)
}

pub(crate) fn preference() -> Option<Device> {
    selected(&PREFERENCE)
}

pub fn set_preference(name: &str) {
    let code = DEVICES
        .into_iter()
        .find(|d| d.name() == name)
        .map_or(0, |d| d as u8);
    if PREFERENCE.swap(code, Ordering::Relaxed) != code {
        VISUAL.store(0, Ordering::Relaxed);
    }
}

#[must_use]
pub fn devices(manifest: &crate::manifest::Manifest) -> Vec<String> {
    let files = manifest.expected();
    let has = |name: &str| files.iter().any(|(f, _)| f == name);
    let mut names = vec![CPU.to_owned()];
    if cfg!(windows) && has("DirectML.dll") {
        names.push(Device::DirectMl.name().into());
    }
    if cfg!(target_os = "macos") {
        names.push(Device::CoreMl.name().into());
    }
    for (name, device) in [("webgpu", Device::Vulkan), ("cuda", Device::Cuda)] {
        if has(&provider_library(name)) {
            names.push(device.name().into());
        }
    }
    names
}

fn provider_library(name: &str) -> String {
    format!(
        "{}onnxruntime_providers_{name}{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_SUFFIX
    )
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn provider_file(name: &str) -> Option<PathBuf> {
    let dir = &LOADED.get()?.as_ref().ok()?.folder;
    let file = dir.join(provider_library(name));
    file.is_file().then_some(file)
}

#[must_use]
pub fn other_provider() -> Option<&'static str> {
    let other = if provider() == CPU {
        LOADED.get()?.as_ref().ok()?.provider
    } else {
        CPU
    };
    (other != provider()).then_some(other)
}

pub fn provider() -> &'static str {
    selected(&VISUAL)
        .or_else(|| selected(&PREFERENCE))
        .map(Device::name)
        .or_else(|| LOADED.get()?.as_ref().ok().map(|l| l.provider))
        .unwrap_or(if cfg!(windows) {
            "DirectML"
        } else if cfg!(target_os = "macos") {
            "CoreML"
        } else {
            CPU
        })
}

#[must_use]
pub fn speech_provider(arch: &Arch) -> &'static str {
    if let Ok(Some(device)) = Device::requested() {
        return device.name();
    }
    let pending;
    let devices = if let Some(Ok(loaded)) = LOADED.get() {
        &loaded.devices
    } else {
        pending = dir().map_or_else(Vec::new, |path| Device::discover(&path));
        &pending
    };
    let first = Device::candidates(devices, Some(arch), None).next();
    first.unwrap_or(Device::Cpu).name()
}

pub(crate) fn select<T>(
    speech: Option<&Arch>,
    mut open: impl FnMut(Device) -> Result<T, MlError>,
) -> Result<T, MlError> {
    let runtime = match LOADED.get() {
        Some(Ok(runtime)) => runtime,
        _ => load_installed()?,
    };
    let requested = if speech.is_some() {
        Device::requested()?
    } else {
        None
    };
    for device in Device::candidates(&runtime.devices, speech, requested) {
        match open(device) {
            Ok(model) => {
                if speech.is_none() {
                    VISUAL.store(device as u8, Ordering::Relaxed);
                }
                LAST.store(device as u8, Ordering::Relaxed);
                return Ok(model);
            }
            Err(error) if requested.is_some() || device == Device::Cpu => return Err(error),
            Err(_) => {}
        }
    }
    Err(MlError::RuntimeMissing)
}

/// The environment variable that turns "no model runtime" from a skip into a
/// failure. Set it on any machine that is *supposed* to have one.
pub const REQUIRE_RUNTIME_ENV: &str = "LUMIT_REQUIRE_ML";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded {
    folder: PathBuf,
    devices: Vec<Device>,
    pub provider: &'static str,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeStatus {
    Missing,
    /// The folder is there and nothing has asked for it yet.
    Present,
    /// [`load`] returned `Ok` since Lumit started.
    Loaded {
        provider: String,
        version: String,
    },
    /// [`load`] was asked and refused. Carries the library's own sentence.
    Failed {
        /// Untranslated, and marked as the library's own words where it is
        /// shown.
        detail: String,
    },
}

/// The one outcome this process has. A failure is remembered as well as a
/// success: `ort` keeps its own handle behind a `OnceLock` too, so a second
/// attempt in the same process would answer the same thing.
static LOADED: OnceLock<Result<Loaded, String>> = OnceLock::new();

/// Open the runtime in `dir` and keep it for the life of the process.
///
/// # Errors
///
/// [`MlError::RuntimeMissing`] when the folder holds no library, which is not
/// recorded so that installing one and asking again works, and
/// [`MlError::RuntimeFailed`] with the library's own words when it will not
/// load.
pub fn load(dir: &Path) -> Result<&'static Loaded, MlError> {
    let library = dir.join(LIBRARY);
    if !library.is_file() {
        return Err(MlError::RuntimeMissing);
    }
    match LOADED.get_or_init(|| open(&library)) {
        Ok(loaded) => Ok(loaded),
        Err(detail) => Err(MlError::RuntimeFailed(detail.clone())),
    }
}

pub fn load_installed() -> Result<&'static Loaded, MlError> {
    load(&dir().ok_or(MlError::RuntimeMissing)?)
}

#[must_use]
pub fn dir() -> Option<PathBuf> {
    store::pack(RUNTIME_ID)
        .filter(|installed| !installed.broken)
        .map(|installed| installed.path)
}

/// Whether the library is open in this process.
///
/// Asked before anything builds a session, because `ort`'s own lazy path goes
/// looking for the library beside the executable and `expect`s when it is not
/// there (§13), and asked before an install or a remove touches the runtime's
/// folder, because an open library cannot be deleted out from under itself.
#[must_use]
pub fn loaded() -> bool {
    matches!(LOADED.get(), Some(Ok(_)))
}

/// The runtime row's reading. Read from the store until something has asked
/// for the library, and from the load's own outcome after that.
#[must_use]
pub fn status() -> RuntimeStatus {
    if let Some(outcome) = LOADED.get() {
        return match outcome {
            Ok(loaded) => RuntimeStatus::Loaded {
                provider: selected(&LAST)
                    .map_or(loaded.provider, Device::name)
                    .to_owned(),
                version: loaded.version.clone(),
            },
            Err(detail) => RuntimeStatus::Failed {
                detail: detail.clone(),
            },
        };
    }
    if dir().is_some() {
        RuntimeStatus::Present
    } else {
        RuntimeStatus::Missing
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn open(library: &Path) -> Result<Loaded, String> {
    #[cfg(windows)]
    if let Some(folder) = library.parent() {
        put_on_path(folder);
    }

    let environment = ort::init_from(library).map_err(|e| e.to_string())?;
    // False means an environment was already configured, which is not a
    // failure: the library is loaded either way.
    let _ = environment.commit();

    let folder = library
        .parent()
        .ok_or_else(|| library.display().to_string())?
        .to_owned();
    let devices = Device::discover(&folder);
    let first = Device::candidates(&devices, None, None).next();
    Ok(Loaded {
        provider: first.unwrap_or(Device::Cpu).name(),
        folder,
        devices,
        version: version(library),
    })
}

#[cfg(target_arch = "wasm32")]
pub(crate) const NOT_HERE: &str = "ONNX Runtime is not in the browser build";

#[cfg(target_arch = "wasm32")]
fn open(_library: &Path) -> Result<Loaded, String> {
    Err(NOT_HERE.into())
}

/// Put `folder` at the front of the process `PATH`.
///
/// Windows resolves a loaded library's own dependents by the standard search
/// order, which starts at the executable's folder and ends at `PATH`, not
/// beside the library that wants them. Without this `onnxruntime.dll` loads
/// and `DirectML.dll` sitting right next to it does not (§13).
#[cfg(windows)]
fn put_on_path(folder: &Path) {
    let existing = std::env::var_os("PATH").unwrap_or_default();
    let mut folders = vec![folder.to_path_buf()];
    folders.extend(std::env::split_paths(&existing));
    if let Ok(joined) = std::env::join_paths(folders) {
        std::env::set_var("PATH", joined);
    }
}

/// What the row says the runtime is.
///
/// The version the runtime addon's own manifest pins, which is the catalogue's
/// pin and the thing that changes when the user installs a different one. Not
/// the library's, because there is no way to ask it: ONNX Runtime reports a
/// version through `OrtGetApiBase`, `ort` reads it on the way in and does not
/// hand it back, and the DirectML build's build-info string carries a commit
/// rather than a release number. With nothing installed - which only happens
/// when something pointed [`load`] at a folder of its own - the library's own
/// words about its build are what is left.
#[cfg(not(target_arch = "wasm32"))]
fn version(library: &Path) -> String {
    store::pack(RUNTIME_ID)
        .filter(|p| p.path.join(LIBRARY) == library)
        .map_or_else(
            || ort::info().to_owned(),
            |installed| installed.manifest.version,
        )
}

/// What a test that needs the runtime does when there is none.
///
/// The pure half of this crate never skips; the half that opens a library
/// does, on every machine that has not installed one, and CI is one of those.
/// A skip and a pass look identical in a summary, so `LUMIT_REQUIRE_ML` is
/// what tells them apart on a machine that is supposed to have the runtime.
///
/// Call it at the skip site and return:
/// ```ignore
/// let Some(dir) = std::env::var_os("LUMIT_ML_RUNTIME_DIR").map(PathBuf::from) else {
///     lumit_ml::runtime::no_runtime();
///     return;
/// };
/// ```
pub fn no_runtime() {
    let set = std::env::var(REQUIRE_RUNTIME_ENV).ok();
    assert!(
        !runtime_is_required(set.as_deref()),
        "no model runtime, but {REQUIRE_RUNTIME_ENV} is set - this machine is \
         supposed to have one (point LUMIT_ML_RUNTIME_DIR at the folder \
         holding {LIBRARY}, or unset the variable to skip)"
    );
    // A closed console must never panic the editor (docs/14), so the skip is
    // written and the result dropped rather than printed.
    let _ = writeln!(std::io::stderr(), "skipping: no model runtime");
}

/// Whether [`REQUIRE_RUNTIME_ENV`]'s value demands a runtime. Unset, empty
/// and `0` all mean "skip politely"; anything else means "this machine has
/// one, and not finding it is the bug". Split out from [`no_runtime`] so the
/// rule can be tested without a process-global environment variable in a
/// parallel suite.
#[must_use]
fn runtime_is_required(value: Option<&str>) -> bool {
    matches!(value, Some(v) if !v.is_empty() && v != "0")
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    /// **A folder with no library is Missing, not Failed.** The two say
    /// different things to the user: one is "install the runtime", the other
    /// is "the runtime you installed will not open", and a wrong answer sends
    /// them to the wrong button.
    #[test]
    fn a_folder_without_the_library_is_missing() {
        let empty = tempfile::tempdir().unwrap();
        assert_eq!(load(empty.path()).unwrap_err(), MlError::RuntimeMissing);
    }
}
