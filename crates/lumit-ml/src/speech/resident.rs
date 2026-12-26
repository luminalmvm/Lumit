use super::{runtime, store, Arch, MlError};
use lumit_budget::{Ledger, Reservation, Tier};
use std::{path::PathBuf, sync::Mutex};

#[derive(Clone, Debug)]
pub struct Activity {
    pub name: String,
    pub provider: &'static str,
    pub bytes: u64,
    pub loading: bool,
    pub alignment: bool,
    pub detecting: bool,
}

static ACTIVITY: Mutex<Option<Activity>> = Mutex::new(None);

pub fn activity() -> Option<Activity> {
    ACTIVITY.try_lock().ok()?.clone()
}

#[derive(Debug)]
struct Display;

impl Drop for Display {
    fn drop(&mut self) {
        *ACTIVITY.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

#[derive(Debug, Clone)]
pub(super) struct Source {
    pub path: PathBuf,
    pub arch: Arch,
    pub name: String,
    pub detecting: bool,
    bytes: u64,
}

#[derive(Debug)]
pub(super) struct Resident<T> {
    pub model: T,
    pub name: String,
    pub device: runtime::Device,
    _memory: Option<Reservation>,
    _display: Display,
}

impl Source {
    pub fn from_pack(pack: &store::Installed) -> Result<Self, MlError> {
        let arch = &pack
            .manifest
            .model
            .as_ref()
            .ok_or(MlError::PackUnreadable)?
            .arch;
        Ok(Self {
            path: pack.path.clone(),
            arch: arch.clone(),
            name: pack.manifest.name.clone(),
            detecting: false,
            bytes: pack.manifest.size,
        })
    }

    /// Load this on the best device there is, or on the processor when it is
    /// one of `failed`, the models a graphics card has already let down.
    pub fn open<T>(
        &self,
        failed: &[String],
        mut open: impl FnMut(runtime::Device) -> Result<T, MlError>,
    ) -> Result<Resident<T>, MlError> {
        let mut load = |device| self.load(device, || open(device));
        if failed.contains(&self.name) {
            return load(runtime::Device::Cpu);
        }
        runtime::select(Some(&self.arch), load)
    }

    pub fn load<T>(
        &self,
        device: runtime::Device,
        open: impl FnOnce() -> Result<T, MlError>,
    ) -> Result<Resident<T>, MlError> {
        let gpu = device != runtime::Device::Cpu;
        let tier = if gpu { Tier::Vram } else { Tier::Ram };
        let workspace = if gpu {
            let mib = match self.arch {
                Arch::GigaAm => 384,
                Arch::Nemotron => 1024,
                Arch::Cohere { .. } | Arch::OmniAlign => 1536,
                Arch::QwenSmall | Arch::QwenLarge => 5120,
                Arch::QwenAlign => 3584,
                _ => 1024,
            };
            mib << 20
        } else {
            self.bytes / 2
        };
        let memory = reserve(tier, self.bytes.saturating_add(workspace))?;
        let _staging = if gpu {
            reserve(Tier::Ram, self.bytes.min(2 << 30))?
        } else {
            None
        };
        let display = Display;
        let mut status = Activity {
            name: self.name.clone(),
            provider: device.name(),
            bytes: self.bytes.saturating_add(workspace),
            loading: true,
            alignment: self.arch.task() == super::Task::Alignment,
            detecting: self.detecting,
        };
        *ACTIVITY.lock().unwrap_or_else(|e| e.into_inner()) = Some(status.clone());
        let model = open()?;
        status.loading = false;
        *ACTIVITY.lock().unwrap_or_else(|e| e.into_inner()) = Some(status);
        Ok(Resident {
            model,
            name: self.name.clone(),
            device,
            _memory: memory,
            _display: display,
        })
    }
}

pub(super) fn reserve(tier: Tier, bytes: u64) -> Result<Option<Reservation>, MlError> {
    let Some((vram, ram)) = lumit_budget::process::process_budgets() else {
        return Ok(None);
    };
    let ledger = Ledger::with_budgets(vram, ram);
    ledger.join_process();
    ledger
        .reserve(tier, bytes)
        .map(Some)
        .map_err(|e| MlError::ModelFailed(e.to_string()))
}
