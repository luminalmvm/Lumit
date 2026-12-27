//! Which standard a file speaks, and the one module and the one plugin the rest
//! of the crate holds.
//!
//! # In plain terms
//!
//! There are two plugin standards, and Lumit hosts both. Everything *after*
//! describe is meant not to know which one it is dealing with — the effect
//! declaration, the broker, the ring, the deadline, the switched-off list and
//! the mix seam are all written once. This file is where the not-knowing starts:
//! two files on disk, two ways of opening them, and from here on one
//! [`AnyModule`] and one [`AnyInstance`] with the same fourteen questions asked
//! of both.
//!
//! It is an enum rather than a trait on purpose. There are exactly two
//! standards, both are known at compile time, and a trait object would buy an
//! open set nobody wants — VST2 is dead for us and recorded as such.
//! What the enum costs is a `match` per question, which is the shortest honest
//! spelling of "these two things answer the same fourteen questions".

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::describe::{ParamDescription, Ports};
use crate::instance::{HostError, Instance};
use crate::module::{Module, ModuleEntry, ModuleError};
use crate::process::{Block, ParamEvent};
use crate::transport::Transport;
use crate::vst3::{Vst3Instance, Vst3Module, BUNDLE_EXTENSION};

const SCAN_RATE: f64 = 48_000.0;

/// Which standard a plugin speaks.
///
/// Carried on the descriptor and across the pipe, because exactly one thing
/// downstream of describe needs it: the prefix its effect's match name is
/// spelled with, which is how a saved project names the plugin it wants back.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum Abi {
    #[default]
    Clap,
    /// VST3 (Steinberg), hosted under the SDK's GPLv3 branch.
    Vst3,
}

impl Abi {
    #[must_use]
    pub const fn prefix(self) -> &'static str {
        match self {
            Self::Clap => lumit_core::fx::builtins::CLAP_MATCH_PREFIX,
            Self::Vst3 => lumit_core::fx::builtins::VST3_MATCH_PREFIX,
        }
    }

    #[must_use]
    pub fn of(path: &Path) -> Option<Self> {
        let ending = path.extension()?;
        if ending.eq_ignore_ascii_case("clap") {
            Some(Self::Clap)
        } else if ending.eq_ignore_ascii_case(BUNDLE_EXTENSION) {
            Some(Self::Vst3)
        } else {
            None
        }
    }
}

#[derive(Clone)]
pub enum AnyModule {
    Clap(Arc<Module>),
    Vst3(Arc<Vst3Module>),
}

impl AnyModule {
    pub fn open(path: &Path) -> Result<Self, ModuleError> {
        match Abi::of(path) {
            Some(Abi::Clap) => Module::open(path).map(|module| Self::Clap(Arc::new(module))),
            Some(Abi::Vst3) => Vst3Module::open(path).map(|module| Self::Vst3(Arc::new(module))),
            None => Err(ModuleError::BadPath),
        }
    }

    #[must_use]
    pub const fn abi(&self) -> Abi {
        match self {
            Self::Clap(_) => Abi::Clap,
            Self::Vst3(_) => Abi::Vst3,
        }
    }

    #[must_use]
    pub fn entries(&self) -> &[ModuleEntry] {
        match self {
            Self::Clap(module) => module.entries(),
            Self::Vst3(module) => module.entries(),
        }
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        match self {
            Self::Clap(module) => module.path(),
            Self::Vst3(module) => module.path(),
        }
    }

    #[must_use]
    pub fn to_path(&self) -> PathBuf {
        self.path().to_path_buf()
    }

    pub fn create(&self, plugin_id: &str) -> Result<AnyInstance, HostError> {
        match self {
            Self::Clap(module) => {
                Instance::create(Arc::clone(module), plugin_id).map(AnyInstance::Clap)
            }
            Self::Vst3(module) => {
                Vst3Instance::create(Arc::clone(module), plugin_id).map(AnyInstance::Vst3)
            }
        }
    }
}

/// One live plugin, whichever standard it speaks.
///
/// The fourteen questions below are every question the host asks a plugin, and
/// they are asked in the order [`crate::HOST_ACTIONS`] and
/// [`crate::VST3_HOST_ACTIONS`] pin.
pub enum AnyInstance {
    Clap(Instance),
    Vst3(Vst3Instance),
}

pub(crate) enum EditorMount {
    Clap(crate::instance::editor::Mount),
    Vst3(crate::vst3::editor::Mount),
}

pub(crate) enum NativeEditor {
    Clap(crate::instance::editor::Editor),
    Vst3(crate::vst3::editor::Editor),
}

impl EditorMount {
    pub(crate) fn open(
        self,
        title: &str,
        placement: crate::ipc::proto::EditorPlacement,
    ) -> Result<NativeEditor, HostError> {
        match self {
            Self::Clap(mount) => mount.open(title, placement).map(NativeEditor::Clap),
            Self::Vst3(mount) => mount.open(title, placement).map(NativeEditor::Vst3),
        }
    }
}

impl AnyInstance {
    pub(crate) fn prepare_editor(&mut self) -> Result<Option<EditorMount>, HostError> {
        match self {
            Self::Clap(plugin) => Ok(plugin.prepare_editor()?.map(EditorMount::Clap)),
            Self::Vst3(plugin) => Ok(plugin.prepare_editor()?.map(EditorMount::Vst3)),
        }
    }

    pub(crate) fn install_editor(&mut self, editor: NativeEditor) -> Result<(), HostError> {
        match (self, editor) {
            (Self::Clap(plugin), NativeEditor::Clap(editor)) => plugin.install_editor(editor),
            (Self::Vst3(plugin), NativeEditor::Vst3(editor)) => plugin.install_editor(editor),
            _ => return Err(HostError::EditorUnavailable),
        }
        Ok(())
    }

    pub(crate) fn editor_visible(&self) -> bool {
        match self {
            Self::Clap(plugin) => plugin.editor_visible(),
            Self::Vst3(plugin) => plugin.editor_visible(),
        }
    }

    pub(crate) fn detach_editor(&mut self) -> (Option<NativeEditor>, Option<[i32; 2]>) {
        match self {
            Self::Clap(plugin) => {
                let (editor, origin) = plugin.detach_editor();
                (editor.map(NativeEditor::Clap), origin)
            }
            Self::Vst3(plugin) => {
                let (editor, origin) = plugin.detach_editor();
                (editor.map(NativeEditor::Vst3), origin)
            }
        }
    }

    pub(crate) fn editor_tick(&mut self) {
        match self {
            Self::Clap(plugin) => plugin.editor_tick(),
            Self::Vst3(plugin) => plugin.editor_tick(),
        }
    }

    pub(crate) fn take_editor_edits(&mut self, accept: impl FnMut(crate::gestures::Edit)) {
        match self {
            Self::Clap(plugin) => plugin.take_edits(accept),
            Self::Vst3(plugin) => plugin.take_edits(accept),
        }
    }

    pub(crate) fn flush_editor_params(&mut self, events: &[ParamEvent]) {
        match self {
            Self::Clap(plugin) => {
                plugin.stop_processing();
                let _ = plugin.flush_params(events);
                let _ = plugin.start_processing();
            }
            Self::Vst3(plugin) => plugin.flush_editor_params(events),
        }
    }
    #[must_use]
    pub fn ports(&self) -> Ports {
        match self {
            Self::Clap(instance) => instance.ports(),
            Self::Vst3(instance) => instance.ports(),
        }
    }

    #[must_use]
    pub fn params(&self) -> Vec<ParamDescription> {
        match self {
            Self::Clap(instance) => instance.params(),
            Self::Vst3(instance) => instance.params(),
        }
    }

    pub(crate) fn starting_params(&mut self) -> Vec<ParamDescription> {
        let mut params = self.params();
        let _ = self.activate(SCAN_RATE);
        if let Self::Vst3(instance) = self {
            instance.settle();
        }
        for param in &mut params {
            let held = match self {
                Self::Clap(instance) => instance.param_value(param.id),
                Self::Vst3(instance) => instance.param_value(param.id),
            };
            if let Some(held) = held.filter(|value| value.is_finite()) {
                param.default = held.max(param.min).min(param.max);
            }
        }
        self.deactivate();
        params
    }

    /// Whether the plugin can report latency at all — the question a describe
    /// may ask, because it needs no active plugin.
    #[must_use]
    pub fn reports_latency(&self) -> bool {
        match self {
            Self::Clap(instance) => instance.reports_latency(),
            Self::Vst3(_) => true,
        }
    }

    /// The latency the plugin reports, in samples. Asked only while active.
    #[must_use]
    pub fn latency(&self) -> u32 {
        match self {
            Self::Clap(instance) => instance.latency(),
            Self::Vst3(instance) => instance.latency(),
        }
    }

    /// Whether its latency is no longer the `opened` one. CLAP's can only be
    /// read again after a restart, so there it is the plugin asking for one.
    #[must_use]
    pub fn wants_restart(&self, opened: u32) -> bool {
        match self {
            Self::Clap(instance) => instance
                .host_flags()
                .restart
                .load(std::sync::atomic::Ordering::Relaxed),
            Self::Vst3(instance) => instance.latency() != opened,
        }
    }

    pub(crate) fn answer_restart(&self) {
        if let Self::Clap(instance) = self {
            let restart = &instance.host_flags().restart;
            restart.store(false, std::sync::atomic::Ordering::Relaxed);
        }
    }

    pub fn set_offline(&mut self, offline: bool) -> bool {
        match self {
            Self::Clap(instance) => instance.set_offline(offline),
            Self::Vst3(instance) => instance.set_offline(offline),
        }
    }

    /// Hand the plugin the blob the project saved, while it is deactivated.
    ///
    /// # Errors
    ///
    /// Whatever the plugin said about it; a refusal is a warning on the way up,
    /// never a lost effect.
    pub fn load_state(&mut self, bytes: &[u8]) -> Result<(), HostError> {
        match self {
            Self::Clap(instance) => instance.load_state(bytes),
            Self::Vst3(instance) => instance.load_state(bytes),
        }
    }

    pub(crate) fn initialise_default_state(&mut self) {
        if let Self::Vst3(plugin) = self {
            if let Ok(state) = plugin.save_state() {
                let _ = plugin.load_state(&state);
            }
        }
    }

    /// The blob to write into the `.lum`. Never parsed, always round-tripped.
    ///
    /// # Errors
    ///
    /// Whatever the plugin said about it.
    pub fn save_state(&self) -> Result<Vec<u8>, HostError> {
        match self {
            Self::Clap(instance) => instance.save_state(),
            Self::Vst3(instance) => instance.save_state(),
        }
    }

    pub(crate) fn snapshot_state(&mut self) -> Result<Vec<u8>, HostError> {
        match self {
            Self::Vst3(plugin) => plugin.save_state(),
            Self::Clap(plugin) => {
                plugin.stop_processing();
                let saved = plugin.save_state();
                plugin.start_processing()?;
                saved
            }
        }
    }

    /// Set parameters outside a block — the "properties win" step, run after the
    /// state and before the plugin is activated.
    ///
    /// # Errors
    ///
    /// Whatever the plugin said about it.
    pub fn flush_params(&mut self, events: &[ParamEvent]) -> Result<(), HostError> {
        match self {
            Self::Clap(instance) => instance.flush_params(events),
            Self::Vst3(instance) => instance.flush_params(events),
        }
    }

    /// Prepare the plugin for 512-frame blocks at `rate` hertz, in stereo.
    ///
    /// # Errors
    ///
    /// The plugin refused the rate, the block size or the stereo pair.
    pub fn activate(&mut self, rate: f64) -> Result<(), HostError> {
        self.activate_routed(rate, Default::default())
    }

    pub(crate) fn activate_routed(
        &mut self,
        rate: f64,
        ports: crate::ipc::proto::PortSetup,
    ) -> Result<(), HostError> {
        match self {
            Self::Clap(instance) => instance.activate_routed(rate, ports),
            Self::Vst3(instance) => instance.activate_routed(rate, ports),
        }
    }

    pub fn start_processing(&mut self) -> Result<(), HostError> {
        match self {
            Self::Clap(instance) => instance.start_processing(),
            Self::Vst3(instance) => instance.start_processing(),
        }
    }

    /// One block: the input planes in, the output planes out.
    ///
    /// `events` need not be sorted — both boundaries sort, because CLAP calls an
    /// unsorted list undefined and real plugins crash on one. `at` is where the
    /// block sits: its running frame count, its place in the comp and the comp's
    /// tempo, handed to CLAP as its transport and to VST3 as its process context.
    ///
    /// # Errors
    ///
    /// The plugin answered its block with an error, or was never started.
    pub fn process(
        &mut self,
        block: &mut Block,
        events: &[ParamEvent],
        at: Transport,
    ) -> Result<(), HostError> {
        block.set_transport(at);
        match self {
            Self::Clap(instance) => {
                block.set_events(events);
                instance.process(block, at.steady)
            }
            Self::Vst3(instance) => instance.process(block, events),
        }
    }

    pub fn stop_processing(&mut self) {
        match self {
            Self::Clap(instance) => instance.stop_processing(),
            Self::Vst3(instance) => instance.stop_processing(),
        }
    }

    pub fn deactivate(&mut self) {
        match self {
            Self::Clap(instance) => instance.deactivate(),
            Self::Vst3(instance) => instance.deactivate(),
        }
    }
}
