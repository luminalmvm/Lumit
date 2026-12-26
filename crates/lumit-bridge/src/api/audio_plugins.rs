use super::BridgeError;
use crate::frb_generated::StreamSink;
use flutter_rust_bridge::frb;
use lumit_project::plugins::PluginPrefs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

#[cfg(not(target_arch = "wasm32"))]
use crate::audio_catalogue::Catalogue;

static SCANNING: AtomicBool = AtomicBool::new(false);
static CATALOGUE_VERSION: AtomicU64 = AtomicU64::new(0);

#[frb(ignore)]
pub(crate) fn catalogue_version() -> u64 {
    CATALOGUE_VERSION.load(Ordering::Acquire)
}

struct ScanSlot;

impl Drop for ScanSlot {
    fn drop(&mut self) {
        SCANNING.store(false, Ordering::Release);
    }
}

#[frb(opaque)]
pub struct AudioPluginScan {
    cancelled: AtomicBool,
}

impl AudioPluginScan {
    #[frb(sync)]
    pub fn new() -> Self {
        Self {
            cancelled: AtomicBool::new(false),
        }
    }

    #[frb(sync)]
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    pub fn run(
        &self,
        module: Option<String>,
        progress: Option<StreamSink<super::effect::BridgeScanProgress>>,
    ) -> Result<BridgeAudioPlugins, BridgeError> {
        prepare(
            module.as_deref().map(Path::new),
            false,
            &|| self.cancelled.load(Ordering::Acquire),
            &mut |path, done, total| {
                if let Some(progress) = &progress {
                    let _ = progress.add(super::effect::BridgeScanProgress {
                        stage: super::effect::BridgeScanStage::Audio,
                        bundle: label_of(path),
                        effect: String::new(),
                        done: u32::try_from(done).unwrap_or(u32::MAX),
                        total: u32::try_from(total).unwrap_or(u32::MAX),
                    });
                }
            },
        )?
        .publish()?;
        Ok(audio_plugin_preferences())
    }
}

impl Default for AudioPluginScan {
    fn default() -> Self {
        Self::new()
    }
}

#[frb(non_opaque)]
pub struct BridgeAudioPluginRow {
    pub effect: Option<String>,
    pub name: String,
    pub vendor: String,
    pub format: String,
    pub module: String,
    pub enabled: bool,
    pub issue: Option<String>,
}

#[frb(non_opaque)]
pub struct BridgeAudioPlugins {
    pub standard_folders: Vec<String>,
    pub custom_folders: Vec<String>,
    pub plugins: Vec<BridgeAudioPluginRow>,
}

pub fn audio_plugin_preferences() -> BridgeAudioPlugins {
    snapshot(PluginPrefs::load_default())
}

pub fn set_audio_plugin_folder(path: String, add: bool) -> Result<BridgeAudioPlugins, BridgeError> {
    let path = PathBuf::from(path);
    if add && (!path.is_absolute() || !path.is_dir()) {
        return Err(BridgeError::MediaPathUnresolved);
    }
    let prefs = PluginPrefs::update_default(|prefs| {
        if add && !prefs.audio_folders.contains(&path) {
            prefs.audio_folders.push(path);
        } else if !add {
            prefs.audio_folders.retain(|folder| folder != &path);
        }
    })
    .map_err(|_| BridgeError::WriteFailed)?;
    Ok(snapshot(prefs))
}

pub fn set_audio_plugin_enabled(
    effect: String,
    enabled: bool,
) -> Result<BridgeAudioPlugins, BridgeError> {
    super::effect::set_plugin_enabled(effect, enabled)?;
    Ok(audio_plugin_preferences())
}

fn paths_as_strings(paths: Vec<PathBuf>) -> Vec<String> {
    paths
        .into_iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect()
}

fn label_of(path: &Path) -> String {
    path.file_stem()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn snapshot(prefs: PluginPrefs) -> BridgeAudioPlugins {
    #[cfg(not(target_arch = "wasm32"))]
    let plugins = {
        let catalogue = Catalogue::load();
        let mut plugins = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for (path, cached) in catalogue.modules {
            let Some(abi) = lumit_aplug::abi::Abi::of(&path) else {
                continue;
            };
            let entries = cached
                .report
                .described
                .into_iter()
                .map(|d| (d.id, d.label, d.vendor))
                .chain(
                    cached
                        .report
                        .deferred
                        .into_iter()
                        .map(|e| (e.id, e.name, e.vendor)),
                );
            for (id, name, vendor) in entries {
                let effect = format!("{}{id}", abi.prefix());
                if seen.insert(effect.clone()) {
                    let format = if effect.starts_with("clap:") {
                        "CLAP"
                    } else {
                        "VST3"
                    };
                    plugins.push(BridgeAudioPluginRow {
                        effect: Some(effect),
                        name,
                        vendor,
                        format: format.to_owned(),
                        module: path.to_string_lossy().into_owned(),
                        enabled: !prefs.disabled.contains(&id),
                        issue: None,
                    });
                }
            }
        }
        for entry in catalogue.skipped {
            if let Some((module, reason)) = entry.split_once(": ") {
                let path = Path::new(module);
                let format = if path.extension().is_some_and(|ext| ext == "vst3") {
                    "VST3"
                } else {
                    "CLAP"
                };
                plugins.push(BridgeAudioPluginRow {
                    effect: None,
                    name: label_of(path),
                    vendor: String::new(),
                    format: format.to_owned(),
                    module: module.to_owned(),
                    enabled: false,
                    issue: Some(reason.to_owned()),
                });
            }
        }
        plugins.sort_by_cached_key(|row| row.name.to_lowercase());
        plugins
    };
    #[cfg(target_arch = "wasm32")]
    let plugins = Vec::new();
    BridgeAudioPlugins {
        standard_folders: paths_as_strings(lumit_aplug::discover::search_paths()),
        custom_folders: paths_as_strings(prefs.audio_folders),
        plugins,
    }
}

#[frb(ignore)]
pub(super) fn prepare(
    retry: Option<&Path>,
    defer: bool,
    cancelled: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(&Path, usize, usize),
) -> Result<PendingScan, BridgeError> {
    SCANNING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed)
        .map_err(|_| BridgeError::AnalysisBusy)?;
    let slot = ScanSlot;
    #[cfg(target_arch = "wasm32")]
    let _ = (retry, defer, cancelled, progress);
    Ok(PendingScan {
        _slot: slot,
        #[cfg(not(target_arch = "wasm32"))]
        scan: scan_inner(retry, defer, cancelled, progress),
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn scan_inner(
    retry: Option<&Path>,
    defer: bool,
    cancelled: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(&Path, usize, usize),
) -> Option<(lumit_aplug::discover::ScanOutcome, bool)> {
    use lumit_aplug::{discover, ipc::broker};

    let prefs = PluginPrefs::load_default();
    let mut paths = discover::search_paths();
    paths.extend(prefs.audio_folders);
    broker::set_disabled(&prefs.disabled);
    let mut catalogue = Catalogue::load();
    if let Some(module) = retry {
        catalogue.modules.remove(module);
    }
    let mut outcome = discover::scan_brokered_controlled(
        &paths,
        &broker::session_disabled(),
        None,
        &mut catalogue.modules,
        progress,
        cancelled,
    );
    if cancelled() {
        return None;
    }
    if !defer && !outcome.late.is_empty() {
        let late = discover::ask_again(
            &outcome.late,
            &broker::session_disabled(),
            None,
            &mut catalogue.modules,
        );
        if cancelled() {
            return None;
        }
        outcome.late = late.late;
        outcome.newly_silent |= late.newly_silent;
        outcome.cache_changed |= late.cache_changed;
        outcome.skipped.extend(late.skipped);
        outcome.found.extend(late.found);
    }
    let persisted =
        catalogue.save_changes(retry.is_some() || outcome.cache_changed, &outcome.skipped);
    Some((outcome, persisted))
}

#[frb(ignore)]
pub(super) struct PendingScan {
    _slot: ScanSlot,
    #[cfg(not(target_arch = "wasm32"))]
    scan: Option<(lumit_aplug::discover::ScanOutcome, bool)>,
}

impl PendingScan {
    #[frb(ignore)]
    pub(super) fn publish(self) -> Result<super::effect::BridgePluginScan, BridgeError> {
        #[cfg(target_arch = "wasm32")]
        return Ok(super::effect::BridgePluginScan::default());
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some((outcome, persisted)) = self.scan else {
                return Ok(super::effect::BridgePluginScan::default());
            };
            let lumit_aplug::catalogue::Changes {
                registered,
                changed,
            } = lumit_aplug::catalogue::publish(outcome.found);
            if changed {
                CATALOGUE_VERSION.fetch_add(1, Ordering::Release);
            }
            if !persisted {
                return Err(BridgeError::WriteFailed);
            }
            Ok(super::effect::BridgePluginScan {
                registered,
                skipped: outcome.skipped,
                late: outcome.late.len() as u32,
                newly_silent: outcome.newly_silent,
            })
        }
    }
}
