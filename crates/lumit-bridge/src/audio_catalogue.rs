use bincode::Options;
use lumit_aplug::describe::{PluginDescriptor, Refusal, ScanReport};
use lumit_aplug::discover::{CachedModule, ScanCache};
use lumit_project::plugins::{self, PluginPrefs};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const MAX_BYTES: u64 = 128 * 1024 * 1024;

#[derive(Default, Serialize, Deserialize)]
pub(crate) struct Catalogue {
    pub modules: ScanCache,
    pub skipped: Vec<String>,
    #[serde(skip)]
    imported: bool,
}

fn path() -> Option<PathBuf> {
    Some(lumit_project::cache_dir()?.join("audio-plugins-v2.bin"))
}

fn codec() -> impl Options {
    bincode::DefaultOptions::new()
        .with_limit(MAX_BYTES)
        .reject_trailing_bytes()
}

impl Catalogue {
    pub fn load() -> Self {
        path()
            .as_deref()
            .and_then(Self::read)
            .or_else(|| previous(&plugins::plugin_prefs_path()?))
            .unwrap_or_default()
    }

    fn read(path: &Path) -> Option<Self> {
        let size = std::fs::metadata(path).ok()?.len();
        if !(32..=MAX_BYTES + 32).contains(&size) {
            return None;
        }
        let bytes = std::fs::read(path).ok()?;
        let (digest, payload) = bytes.split_at_checked(32)?;
        if blake3::hash(payload).as_bytes() != digest {
            return None;
        }
        codec().deserialize(payload).ok()
    }

    pub fn save_changes(&mut self, changed: bool, skipped: &[String]) -> bool {
        if !changed && !self.imported && self.skipped == skipped {
            return true;
        }
        let Some(path) = path() else {
            return false;
        };
        self.skipped = skipped.to_vec();
        let mut bytes = vec![0; 32];
        if codec().serialize_into(&mut bytes, self).is_err() {
            return false;
        }
        let digest = blake3::hash(&bytes[32..]);
        bytes[..32].copy_from_slice(digest.as_bytes());
        if plugins::replace(&path, &bytes).is_err() {
            return false;
        }
        if self.imported {
            let _ = PluginPrefs::update_default(|_| {});
            self.imported = false;
        }
        true
    }
}

#[derive(Deserialize)]
struct Previous {
    audio_cache: BTreeMap<PathBuf, PreviousModule>,
    #[serde(default)]
    audio_rejections: Vec<String>,
}
#[derive(Deserialize)]
struct PreviousModule {
    revision: u32,
    stamp: (u64, u64),
    disabled: BTreeSet<String>,
    described: Vec<PluginDescriptor>,
    rejected: Vec<Refusal>,
}

fn previous(path: &Path) -> Option<Catalogue> {
    let old: Previous = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    let modules = old
        .audio_cache
        .into_iter()
        .filter_map(|(path, item)| {
            item.disabled.is_empty().then_some((
                path,
                CachedModule {
                    revision: item.revision,
                    disabled: BTreeSet::new(),
                    silent: false,
                    stamp: item.stamp,
                    report: ScanReport {
                        deferred: Vec::new(),
                        described: item.described,
                        rejected: item.rejected,
                    },
                },
            ))
        })
        .collect();
    Some(Catalogue {
        modules,
        skipped: old.audio_rejections,
        imported: true,
    })
}
