//! VST3: the second standard, onto the road the first one built.
//!
//! # In plain terms
//!
//! CLAP and VST3 are two ways of saying the same five things — what am I, what
//! knobs have I got, here is a block of sound, here is what I remember, how far
//! behind do I run. [`crate::module`] and [`crate::instance`] say them in CLAP.
//! This file says them in VST3, and hands back **exactly the same values**:
//! a [`PluginDescriptor`] and, through [`crate::abi::AnyInstance`], a plugin
//! that plays 512 frames at a time. Nothing past describe knows which standard
//! it is talking to — the effect declaration, the broker, the ring, the
//! watchdog, the switched-off list and the mix seam are all AP1–AP3's, unchanged
//! (docs/impl/audio-plugins.md §5).
//!
//! Three things about VST3 are genuinely different from CLAP, and all three are
//! handled here so that nothing above has to know:
//!
//! 1. **A plugin is two objects, not one.** The `IComponent`/`IAudioProcessor`
//!    half makes the sound; the `IEditController` half owns the parameters. They
//!    may be separate classes the host has to find and wire together, and a
//!    state load has to reach **both** of them or the knobs and the sound
//!    disagree after a reload (§9's first trap).
//! 2. **Values travel normalised.** A VST3 automation queue carries nought to
//!    one; Lumit's properties carry the plain number a person reads. The
//!    controller does the conversion, at the boundary, every time — never cached
//!    across a state load, because a plugin re-scales its ranges out of a blob.
//! 3. **There is no "flush".** CLAP can hand a plugin a parameter value outside
//!    a block; VST3's processor learns values only from the queue that rides
//!    with a block. So the values a project holds are carried here and laid into
//!    **every** block as its baseline, with that block's own automation over the
//!    top. That is what makes "properties win over stale state" true for VST3 as
//!    well, and it costs one queue point per parameter per block.
//!
//! # Where the code comes from
//!
//! The declarations are the `vst3` crate (MIT/Apache-2.0) — flat `#[repr(C)]`
//! vtables of exactly the shape Steinberg's own plain-C projection declares, and
//! the same interface ids. **No SDK source is vendored and none is needed to
//! build.** Lumit hosts under the VST3 SDK's GPLv3 branch, which is the whole
//! reason VST3 is hostable here at all (docs/impl/audio-plugins.md §1).
//!
//! # Thread role and contract
//!
//! As [`crate::instance`]: plugin-facing, full of raw pointers, no panic may
//! cross back into C, and no lock is held across a call into a plugin. The
//! objects this host implements for the plugin to call — the stream, the
//! parameter queues, the component handler, the host context — take no lock and
//! answer from a `Cell` or a `RefCell` that is never borrowed twice.

// The generated enum constants are `c_int` on Windows and `c_uint` everywhere
// else, while the struct fields and arguments they go into are always `int32`.
// So every `as i32` below is redundant on this platform and required on the
// next, and clippy can only ever see one of the two.
#![allow(clippy::unnecessary_cast)]

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;

use vst3::Steinberg::Vst::{
    BusDirections_, BusInfo, BusTypes_, IAudioProcessor, IAudioProcessorTrait, IComponent,
    IComponentHandler, IComponentTrait, IEditController, IEditControllerTrait, IHostApplication,
    IHostApplicationTrait, MediaTypes_, ParameterInfo, ParameterInfo_::ParameterFlags_, String128,
    TChar,
};
use vst3::Steinberg::{
    kInvalidArgument, kResultOk, tresult, FUnknown, IPluginBaseTrait, IPluginFactory,
    IPluginFactory2, IPluginFactory2Trait, IPluginFactoryTrait, PClassInfo, PClassInfo2, TUID,
};
use vst3::{uid, Class, ComPtr, ComWrapper};

use crate::describe::{ParamDescription, PortInfo, Ports};
use crate::instance::HostError;
use crate::module::{ModuleEntry, ModuleError};
use crate::port_routing::PortRouting;
use vst3::Steinberg::Vst::AudioBusBuffers;
mod handler;
mod messages;
mod ports;
mod processing;
mod queues;
mod state;
use handler::Handler;
use queues::Changes;
#[cfg(windows)]
pub(crate) mod editor;

/// The class category a plugin that makes sound declares. VST3 spells the
/// category as prose in a fixed-width field; a module also holds controller
/// classes and other furniture, and only this one is an effect.
const AUDIO_MODULE_CLASS: &str = "Audio Module Class";

pub const BUNDLE_EXTENSION: &str = "vst3";

/// The binary inside a `.vst3` bundle, or the bundle itself where it is a plain
/// library.
///
/// A VST3 bundle is a folder with the plugin's real library at
/// `Contents/<architecture>/<name>.vst3`, and the architecture folder is named
/// by the platform rather than by anything readable off the file. The legacy
/// shape — a plain DLL called `Something.vst3` — is still installed by plenty of
/// vendors and is accepted as it is.
#[must_use]
pub fn payload(bundle: &Path) -> Option<PathBuf> {
    if bundle.is_file() {
        return Some(bundle.to_path_buf());
    }
    let contents = bundle.join("Contents");
    for folder in architecture_folders() {
        let dir = contents.join(folder);
        if let Some(found) = first_file(&dir) {
            return Some(found);
        }
    }
    let mut folders: Vec<PathBuf> = std::fs::read_dir(&contents)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    folders.sort();
    folders.iter().find_map(|dir| first_file(dir))
}

fn architecture_folders() -> &'static [&'static str] {
    #[cfg(target_os = "windows")]
    {
        &["x86_64-win", "arm64-win", "x86-win"]
    }
    #[cfg(target_os = "macos")]
    {
        &["MacOS"]
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        &["x86_64-linux", "aarch64-linux"]
    }
}

fn first_file(dir: &Path) -> Option<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file())
        .collect();
    files.sort();
    files.into_iter().next()
}

/// One loaded `.vst3` bundle.
///
/// The mirror of [`crate::module::Module`], and **not `Sync`** for the same
/// reason: one instance is driven by one thread, and parallelism is across
/// layers (docs/impl/audio-plugins.md §5).
pub struct Vst3Module {
    /// Released before the module is shut down and the library unloaded, which
    /// is why it is an `Option` rather than a plain pointer: `Drop` has to take
    /// it out in order.
    factory: Option<ComPtr<IPluginFactory>>,
    exit: Option<unsafe extern "system" fn() -> bool>,
    /// Kept so the library outlives every pointer taken out of it.
    library: libloading::Library,
    /// The **bundle**, not the binary: it is the key the broker table is keyed
    /// by, and the thing a person would point at.
    path: PathBuf,
    entries: Vec<ModuleEntry>,
}

// SAFETY: as `crate::module::Module` — the module owns the library, and the
// factory pointer is into it. Moving a module to the thread that will drive it
// moves the whole plugin.
unsafe impl Send for Vst3Module {}
// SAFETY: as above; the one shared method that calls into the plugin,
// `create`, carries VST3's main-thread rule in its contract.
unsafe impl Sync for Vst3Module {}

impl Vst3Module {
    pub fn open(bundle: &Path) -> Result<Self, ModuleError> {
        let binary = payload(bundle).ok_or(ModuleError::BadPath)?;
        // SAFETY: loading a library runs its initialisers, which is inherently
        // third-party code. The isolation that makes it survivable is the
        // broker process, not a Rust keyword.
        let library = unsafe { libloading::Library::new(&binary) }
            .map_err(|error| ModuleError::NotLoaded(error.to_string()))?;

        // The module's own start-up, called once before anything else, exactly
        // as the SDK requires. A bundle that exports none is not broken — some
        // ship without one — so a missing symbol is not a refusal.
        for name in entry_symbols() {
            // SAFETY: the symbol, where present, is the module's own entry
            // point, whose signature the SDK fixes.
            let found =
                unsafe { library.get::<unsafe extern "system" fn(*mut c_void) -> bool>(name) };
            if let Ok(entry) = found {
                // SAFETY: the module's own function, called once, first.
                // ponytail: macOS's `bundleEntry` is handed null rather than
                // this bundle's `CFBundleRef`; nothing in the SDK's own hosting
                // module dereferences it, and building a CFBundle here would
                // pull Core Foundation into a Windows-first crate.
                if !unsafe { entry(std::ptr::null_mut()) } {
                    return Err(ModuleError::InitRefused);
                }
                break;
            }
        }

        // SAFETY: the one symbol every VST3 module must export, with the
        // signature the SDK fixes.
        let get_factory = unsafe {
            library.get::<unsafe extern "system" fn() -> *mut IPluginFactory>(b"GetPluginFactory\0")
        }
        .map_err(|_| ModuleError::NoEntry)?;
        // SAFETY: the module's own function, called after its entry point.
        let raw = unsafe { get_factory() };
        // SAFETY: the factory comes back with one reference already taken,
        // which is what `from_raw` adopts.
        let factory = unsafe { ComPtr::from_raw(raw) }.ok_or(ModuleError::NoFactory)?;

        let exit = exit_symbols().iter().find_map(|name| {
            // SAFETY: the symbol, where present, is the module's own
            // shutdown, whose signature the SDK fixes.
            unsafe { library.get::<unsafe extern "system" fn() -> bool>(name) }
                .ok()
                .map(|symbol| *symbol)
        });

        let mut module = Self {
            factory: Some(factory),
            exit,
            library,
            path: bundle.to_path_buf(),
            entries: Vec::new(),
        };
        module.entries = module.read_entries();
        Ok(module)
    }

    #[must_use]
    pub fn entries(&self) -> &[ModuleEntry] {
        &self.entries
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn read_entries(&self) -> Vec<ModuleEntry> {
        let Some(factory) = self.factory.as_ref() else {
            return Vec::new();
        };
        let two = factory.cast::<IPluginFactory2>();
        // SAFETY: the factory's own function, on a live factory.
        let count = unsafe { factory.countClasses() };
        let mut entries = Vec::new();
        for index in 0..count {
            let mut info = blank_class_info();
            // SAFETY: `index` is below the count just reported, and `info` is a
            // writable `PClassInfo`.
            if unsafe { factory.getClassInfo(index, &mut info) } != kResultOk {
                continue;
            }
            if text_of(&info.category) != AUDIO_MODULE_CLASS {
                continue;
            }
            let (vendor, version, features) = match two.as_ref() {
                Some(two) => {
                    let mut wide = blank_class_info2();
                    // SAFETY: as `getClassInfo`, with a writable `PClassInfo2`.
                    if unsafe { two.getClassInfo2(index, &mut wide) } == kResultOk {
                        (
                            text_of(&wide.vendor),
                            text_of(&wide.version),
                            text_of(&wide.subCategories)
                                .split('|')
                                .filter(|word| !word.is_empty())
                                .map(str::to_owned)
                                .collect(),
                        )
                    } else {
                        (String::new(), String::new(), Vec::new())
                    }
                }
                None => (String::new(), String::new(), Vec::new()),
            };
            entries.push(ModuleEntry {
                id: hex_of(&info.cid),
                name: text_of(&info.name),
                vendor,
                version,
                features,
            });
        }
        entries
    }

    fn cid_of(&self, plugin_id: &str) -> Option<TUID> {
        self.entries
            .iter()
            .find(|entry| entry.id == plugin_id)
            .and_then(|_| tuid_from_hex(plugin_id))
    }

    fn create<I: vst3::Interface>(&self, cid: &TUID) -> Option<ComPtr<I>> {
        let factory = self.factory.as_ref()?;
        let mut obj: *mut c_void = std::ptr::null_mut();
        let iid = I::IID;
        // SAFETY: the factory's own function, with a class id and an interface
        // id that both live for the call and a writable out pointer.
        let result = unsafe {
            factory.createInstance(
                cid.as_ptr().cast(),
                iid.as_ptr().cast(),
                std::ptr::addr_of_mut!(obj),
            )
        };
        if result != kResultOk || obj.is_null() {
            return None;
        }
        // SAFETY: `createInstance` answers with one reference already taken.
        unsafe { ComPtr::from_raw(obj.cast::<I>()) }
    }
}

impl Drop for Vst3Module {
    fn drop(&mut self) {
        // The factory goes before the module is shut down, and the module before
        // the library is unloaded. Any other order unloads a library somebody is
        // still inside.
        drop(self.factory.take());
        if let Some(exit) = self.exit {
            // SAFETY: the module's own function, paired with the entry point
            // that succeeded in `open`, after every object from it is released
            // — each instance holds an `Arc` of this module.
            unsafe { exit() };
        }
        let _ = &self.library;
    }
}

fn entry_symbols() -> &'static [&'static [u8]] {
    #[cfg(target_os = "windows")]
    {
        &[b"InitDll\0"]
    }
    #[cfg(target_os = "macos")]
    {
        &[b"bundleEntry\0", b"BundleEntry\0"]
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        &[b"ModuleEntry\0"]
    }
}

fn exit_symbols() -> &'static [&'static [u8]] {
    #[cfg(target_os = "windows")]
    {
        &[b"ExitDll\0"]
    }
    #[cfg(target_os = "macos")]
    {
        &[b"bundleExit\0", b"BundleExit\0"]
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        &[b"ModuleExit\0"]
    }
}

#[cfg(windows)]
#[derive(Default)]
pub struct ControllerUpdates {
    controller: Option<ComPtr<IEditController>>,
    module: Option<Arc<Vst3Module>>,
    values: Vec<(u32, f64)>,
}

pub struct Vst3Instance {
    /// Kept so the module outlives the plugin.
    module: Arc<Vst3Module>,
    component: ComPtr<IComponent>,
    processor: ComPtr<IAudioProcessor>,
    /// The parameter half. `None` for a plugin that offers no controller at
    /// all, which is a plugin with no rows — not a failure.
    controller: Option<ComPtr<IEditController>>,
    /// Whether that half is an **object of its own** rather than the component
    /// wearing a second face. It decides one thing, and it decides it twice: a
    /// single-object plugin is initialised once and terminated once.
    split: bool,
    /// The handler the controller was given, kept alive for as long as it holds
    /// the pointer.
    handler: ComWrapper<Handler>,
    /// The `IHostApplication` both halves were initialised with, likewise.
    context: ComWrapper<HostContext>,
    /// The queues one block's parameter values are laid into, allocated once.
    changes: ComWrapper<Changes>,
    outgoing: ComWrapper<Changes>,
    /// The project's values, in **plain** units, by the plugin's own parameter
    /// id. Sent as its initial values: VST3's processor has no door
    /// for a value outside a block, so the host carries them (see this module's
    /// note).
    initial: Vec<(u32, f64)>,
    applied: BTreeMap<u32, f64>,
    #[cfg(windows)]
    audio: processing::AudioState,
    offline: bool,
    activated: bool,
    processing: bool,
    routing: Option<PortRouting>,
    inputs: Vec<AudioBusBuffers>,
    outputs: Vec<AudioBusBuffers>,
    connections: Option<messages::Connections>,
    #[cfg(windows)]
    editor: Option<editor::Editor>,
    #[cfg(windows)]
    edits: std::sync::mpsc::Receiver<crate::gestures::Edit>,
}

// SAFETY: an instance owns everything it points at — the module keeps the
// library loaded, the boxed host objects outlive the plugin — so moving it to
// the thread that will process it moves the whole plugin. Deliberately not
// `Sync`: one instance is processed single-threaded.
unsafe impl Send for Vst3Instance {}

impl Vst3Instance {
    pub fn create(module: Arc<Vst3Module>, plugin_id: &str) -> Result<Self, HostError> {
        let cid = module
            .cid_of(plugin_id)
            .ok_or_else(|| HostError::NoSuchPlugin(plugin_id.to_owned()))?;
        let component: ComPtr<IComponent> = module.create(&cid).ok_or(HostError::NotCreated)?;

        let context = ComWrapper::new(HostContext);
        let as_unknown = context
            .to_com_ptr::<FUnknown>()
            .ok_or(HostError::NotCreated)?;
        // SAFETY: the plugin's own function, called once, before anything else,
        // with a host context that outlives the plugin.
        if unsafe { component.initialize(as_unknown.as_ptr()) } != kResultOk {
            return Err(HostError::InitRefused);
        }

        let processor = component
            .cast::<IAudioProcessor>()
            .ok_or(HostError::NoExtension("IAudioProcessor"))?;

        // The controller is either a class of its own — the split the SDK
        // encourages — or the component wearing a second face. Both are ordinary
        // and the host must handle both. Which one it turned out to be is
        // remembered, because a single-object plugin must be initialised and
        // terminated **once**, not twice: naming the class id is a plugin saying
        // where its controller *is*, not a promise that the factory will build
        // one.
        let mut controller_cid: TUID = [0; 16];
        // SAFETY: the plugin's own function, with a writable class id.
        let names_one =
            unsafe { component.getControllerClassId(std::ptr::addr_of_mut!(controller_cid)) }
                == kResultOk;
        let separate: Option<ComPtr<IEditController>> = if names_one {
            module.create(&controller_cid)
        } else {
            None
        };
        let split = separate.is_some();
        let controller = match separate {
            Some(controller) => {
                // SAFETY: the controller's own function, called once, first.
                unsafe { controller.initialize(as_unknown.as_ptr()) };
                Some(controller)
            }
            None => component.cast::<IEditController>(),
        };

        #[cfg(windows)]
        let (handler, edits) = Handler::new();
        #[cfg(not(windows))]
        let handler = Handler::default();
        let handler = ComWrapper::new(handler);
        let connections = controller
            .as_ref()
            .filter(|_| split)
            .and_then(|controller| messages::Connections::open(&component, controller));
        if let Some(controller) = controller.as_ref() {
            if let Some(pointer) = handler.to_com_ptr::<IComponentHandler>() {
                // SAFETY: the controller's own function, with a handler that
                // outlives it.
                unsafe { controller.setComponentHandler(pointer.as_ptr()) };
            }
        }

        Ok(Self {
            module,
            component,
            processor,
            controller,
            split,
            handler,
            context,
            changes: ComWrapper::new(Changes::default()),
            outgoing: ComWrapper::new(Changes::default()),
            initial: Vec::new(),
            applied: BTreeMap::new(),
            #[cfg(windows)]
            audio: processing::AudioState::default(),
            offline: false,
            activated: false,
            processing: false,
            routing: None,
            inputs: Vec::new(),
            outputs: Vec::new(),
            connections,
            #[cfg(windows)]
            editor: None,
            #[cfg(windows)]
            edits,
        })
    }

    #[must_use]
    pub fn module(&self) -> &Arc<Vst3Module> {
        &self.module
    }

    /// Whether the plugin has asked to be brought up again — VST3's way of
    /// saying "my latency changed", the same signal CLAP sends with
    /// `request_restart` (docs/impl/audio-plugins.md §4).
    #[must_use]
    pub fn wants_restart(&self) -> bool {
        self.handler.restart.load(Ordering::Relaxed)
    }

    #[must_use]
    pub fn ports(&self) -> Ports {
        Ports {
            inputs: self.buses(true),
            outputs: self.buses(false),
        }
    }

    /// How many buses one direction has. Asked on its own where the count is
    /// all that is wanted — activating them — so that switching a bus off does
    /// not also re-read every bus's name.
    fn bus_count(&self, is_input: bool) -> i32 {
        let direction = if is_input {
            BusDirections_::kInput
        } else {
            BusDirections_::kOutput
        };
        // SAFETY: the plugin's own function, on a live component.
        unsafe {
            self.component
                .getBusCount(MediaTypes_::kAudio as i32, direction as i32)
        }
    }

    fn buses(&self, is_input: bool) -> Vec<PortInfo> {
        let direction = if is_input {
            BusDirections_::kInput
        } else {
            BusDirections_::kOutput
        };
        let media = MediaTypes_::kAudio as i32;
        // SAFETY: the plugin's own function, on a live component.
        let count = unsafe { self.component.getBusCount(media, direction as i32) };
        let mut ports = Vec::with_capacity(count.max(0) as usize);
        for index in 0..count {
            let mut info = blank_bus_info();
            // SAFETY: `index` is below the count just reported, and `info` is a
            // writable `BusInfo`.
            let ok = unsafe {
                self.component
                    .getBusInfo(media, direction as i32, index, &mut info)
            };
            if ok != kResultOk {
                continue;
            }
            ports.push(PortInfo {
                id: index.max(0) as u32,
                name: wide_text(&info.name),
                main: info.busType == BusTypes_::kMain as i32,
                channels: info.channelCount.max(0) as u32,
            });
        }
        ports
    }

    /// Every parameter the controller declares, in its own order, with **plain**
    /// ranges and CLAP's flag word.
    ///
    /// The flags are translated rather than carried, so that
    /// [`ParamDescription::row_worthy`] asks one question of both standards and
    /// the schema is minted by one piece of code.
    #[must_use]
    pub fn params(&self) -> Vec<ParamDescription> {
        let Some(controller) = self.controller.as_ref() else {
            return Vec::new();
        };
        // SAFETY: the controller's own function, on a live controller.
        let count = unsafe { controller.getParameterCount() };
        let mut params = Vec::with_capacity(count.max(0) as usize);
        for index in 0..count {
            let mut info = blank_parameter_info();
            // SAFETY: `index` is below the count just reported, and `info` is a
            // writable `ParameterInfo`.
            if unsafe { controller.getParameterInfo(index, &mut info) } != kResultOk {
                continue;
            }
            // SAFETY: the controller's own conversion, on a live controller.
            let (min, max, default) = unsafe {
                (
                    controller.normalizedParamToPlain(info.id, 0.0),
                    controller.normalizedParamToPlain(info.id, 1.0),
                    controller.normalizedParamToPlain(info.id, info.defaultNormalizedValue),
                )
            };
            params.push(ParamDescription {
                id: info.id,
                name: wide_text(&info.title),
                module: String::new(),
                min,
                max,
                default,
                flags: clap_flags_of(&info),
            });
        }
        params
    }

    /// Whether the plugin can report latency. Every VST3 processor can, so this
    /// is always true — the number is still read off the live instance, because
    /// latency changes with the parameters (§4).
    #[must_use]
    pub const fn reports_latency(&self) -> bool {
        true
    }

    /// The latency the plugin reports, in samples.
    #[must_use]
    pub fn latency(&self) -> u32 {
        // SAFETY: the plugin's own function, on a live processor.
        unsafe { self.processor.getLatencySamples() }
    }

    /// Tell the plugin whether this is an export or a preview. VST3 carries the
    /// answer in `setupProcessing`, so it is remembered here and applied at
    /// [`Vst3Instance::activate`].
    pub fn set_offline(&mut self, offline: bool) -> bool {
        self.offline = offline;
        true
    }
}

impl Drop for Vst3Instance {
    fn drop(&mut self) {
        #[cfg(windows)]
        self.editor.take();
        self.deactivate();
        self.connections.take();
        if let Some(controller) = self.controller.as_ref() {
            // SAFETY: the controller's own functions — the handler is dropped
            // after this, so it is still alive while the controller lets go of
            // it. `terminate` only where the controller is an object of its own:
            // the component's own is called below, and calling it twice on one
            // object is how a single-object plugin is torn down twice.
            unsafe {
                controller.setComponentHandler(std::ptr::null_mut());
                if self.split {
                    controller.terminate();
                }
            }
        }
        // SAFETY: the plugin's own function, paired with the `initialize` that
        // succeeded. The module `Arc` is dropped after this, so the library is
        // still loaded while the plugin tears itself down.
        unsafe { self.component.terminate() };
        let _ = (&self.context, &self.handler, &self.changes);
    }
}

/// The host, as the plugin sees it.
///
/// It answers its name and refuses to build anything, which is a complete and
/// honest answer: the objects a plugin asks a host to create — messages,
/// attribute lists — belong to the connection between the two halves, and v1
/// does not wire one (see [`Vst3Instance::create`]).
struct HostContext;

impl Class for HostContext {
    type Interfaces = (IHostApplication,);
}

impl IHostApplicationTrait for HostContext {
    unsafe fn getName(&self, name: *mut String128) -> tresult {
        if name.is_null() {
            return kInvalidArgument;
        }
        // SAFETY: the caller guarantees a writable `String128`.
        unsafe { write_wide(&mut *name, "Lumit") };
        kResultOk
    }

    unsafe fn createInstance(
        &self,
        cid: *mut TUID,
        iid: *mut TUID,
        obj: *mut *mut c_void,
    ) -> tresult {
        let (Some(cid), Some(iid), Some(obj)) =
            (unsafe { cid.as_ref() }, unsafe { iid.as_ref() }, unsafe {
                obj.as_mut()
            })
        else {
            return kInvalidArgument;
        };
        messages::create(cid, iid, obj)
    }
}

/// One VST3 parameter's flags, in CLAP's word.
///
/// The two standards ask the same four questions with different spellings, so
/// the answer is translated once, here, and
/// [`ParamDescription::row_worthy`](crate::describe::ParamDescription::row_worthy)
/// stays one rule for both.
fn clap_flags_of(info: &ParameterInfo) -> u32 {
    use clap_sys::ext::params::{
        CLAP_PARAM_IS_AUTOMATABLE, CLAP_PARAM_IS_BYPASS, CLAP_PARAM_IS_HIDDEN,
        CLAP_PARAM_IS_READONLY, CLAP_PARAM_IS_STEPPED,
    };
    let mut flags = 0;
    if info.flags & ParameterFlags_::kCanAutomate != 0 {
        flags |= CLAP_PARAM_IS_AUTOMATABLE;
    }
    if info.flags & ParameterFlags_::kIsHidden != 0 {
        flags |= CLAP_PARAM_IS_HIDDEN;
    }
    if info.flags & ParameterFlags_::kIsReadOnly != 0 {
        flags |= CLAP_PARAM_IS_READONLY;
    }
    if info.flags & ParameterFlags_::kIsBypass != 0 {
        flags |= CLAP_PARAM_IS_BYPASS;
    }
    if info.stepCount > 0 {
        flags |= CLAP_PARAM_IS_STEPPED;
    }
    flags
}

const PROCESSOR_LENGTH: usize = 4;

/// The two halves of a VST3 state, as one blob.
///
/// Four bytes of length and then the two runs. It is not a format anybody parses
/// — the `.lum` round-trips it whole — but it has to be split back into two
/// streams, and a length is the only honest way to do that.
#[must_use]
pub fn join_state(processor: &[u8], controller: &[u8]) -> Vec<u8> {
    let mut blob = Vec::with_capacity(PROCESSOR_LENGTH + processor.len() + controller.len());
    blob.extend_from_slice(&u32::try_from(processor.len()).unwrap_or(0).to_le_bytes());
    blob.extend_from_slice(processor);
    blob.extend_from_slice(controller);
    blob
}

/// The two halves back out. A blob too short to hold a length is all the
/// processor's, which is what a blob written by another program would be.
#[must_use]
pub fn split_state(blob: &[u8]) -> (&[u8], &[u8]) {
    let Some(head) = blob.get(..PROCESSOR_LENGTH) else {
        return (blob, &[]);
    };
    let mut four = [0u8; PROCESSOR_LENGTH];
    four.copy_from_slice(head);
    let length = u32::from_le_bytes(four) as usize;
    let body = blob.get(PROCESSOR_LENGTH..).unwrap_or(&[]);
    match body.split_at_checked(length) {
        Some(halves) => halves,
        None => (blob, &[]),
    }
}

/// A class id as the 32 hex digits that name it.
///
/// The plugin's identifier, everywhere: it is what the switched-off list holds,
/// what the effect's match name is spelled from, and what a saved project
/// stores. It is a class id rather than a name for the same reason a row is
/// `p<number>` rather than a label — the id is what the vendor promises not to
/// change (docs/impl/audio-plugins.md §4).
#[must_use]
pub fn hex_of(cid: &TUID) -> String {
    let mut text = String::with_capacity(32);
    for byte in cid {
        text.push_str(&format!("{:02x}", *byte as u8));
    }
    text
}

#[must_use]
pub fn tuid_from_hex(text: &str) -> Option<TUID> {
    if text.len() != 32 {
        return None;
    }
    let mut cid: TUID = [0; 16];
    for (index, slot) in cid.iter_mut().enumerate() {
        let pair = text.get(index * 2..index * 2 + 2)?;
        *slot = u8::from_str_radix(pair, 16).ok()? as i8;
    }
    Some(cid)
}

/// A fixed-width C string field, as one of ours. Empty for anything that is not
/// UTF-8 — a report line, never a failure.
fn text_of(field: &[i8]) -> String {
    let bytes: Vec<u8> = field
        .iter()
        .take_while(|byte| **byte != 0)
        .map(|byte| *byte as u8)
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// A VST3 `String128` — UTF-16, nul-terminated — as one of ours.
fn wide_text(field: &[TChar]) -> String {
    let units: Vec<u16> = field
        .iter()
        .take_while(|unit| **unit != 0)
        .copied()
        .collect();
    String::from_utf16_lossy(&units)
}

/// One of ours into a `String128`, nul-terminated and never overrun.
fn write_wide(field: &mut [TChar], text: &str) {
    let mut written = 0;
    for (slot, unit) in field.iter_mut().zip(text.encode_utf16()) {
        *slot = unit;
        written += 1;
    }
    if let Some(slot) = field.get_mut(written.min(field.len().saturating_sub(1))) {
        *slot = 0;
    }
}

fn blank_class_info() -> PClassInfo {
    PClassInfo {
        cid: [0; 16],
        cardinality: 0,
        category: [0; 32],
        name: [0; 64],
    }
}

fn blank_class_info2() -> PClassInfo2 {
    PClassInfo2 {
        cid: [0; 16],
        cardinality: 0,
        category: [0; 32],
        name: [0; 64],
        classFlags: 0,
        subCategories: [0; 128],
        vendor: [0; 64],
        version: [0; 64],
        sdkVersion: [0; 64],
    }
}

fn blank_bus_info() -> BusInfo {
    BusInfo {
        mediaType: 0,
        direction: 0,
        channelCount: 0,
        name: [0; 128],
        busType: 0,
        flags: 0,
    }
}

fn blank_parameter_info() -> ParameterInfo {
    ParameterInfo {
        id: 0,
        title: [0; 128],
        shortTitle: [0; 128],
        units: [0; 128],
        stepCount: 0,
        defaultNormalizedValue: 0.0,
        unitId: 0,
        flags: 0,
    }
}

/// A class id from four words, the way the SDK's own headers spell one — the
/// byte order differs between Windows and everywhere else, and this is the
/// single place that knows it.
#[must_use]
pub const fn class_id(a: u32, b: u32, c: u32, d: u32) -> TUID {
    uid(a, b, c, d)
}
