use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use bincode::Options;
use serde::{Deserialize, Serialize};

use super::{stamp, HOST, SCAN_FRAME};
use crate::describe::PluginDescriptor;
use crate::gpu::{self, GpuApi};
use crate::ipc::broker::{broker_exe, Broker, BrokerConfig};
use crate::ipc::pipe::MAX_MESSAGE_BYTES;
use crate::ipc::shm::hash_bytes;

#[derive(Serialize, Deserialize)]
struct Description {
    binary: (u64, u128),
    plugins: Arc<[PluginDescriptor]>,
    paths: Vec<Option<GpuApi>>,
    refused: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct Catalogue {
    build: String,
    env: Vec<(String, String)>,
    entries: BTreeMap<PathBuf, Description>,
}

pub(super) struct Cache {
    file: PathBuf,
    catalogue: Catalogue,
    changed: bool,
}

fn read(file: &Path) -> Option<Catalogue> {
    if std::fs::metadata(file).ok()?.len() > MAX_MESSAGE_BYTES as u64 {
        return None;
    }
    let data = std::fs::read(file).ok()?;
    let (header, bytes) = data.split_at_checked(8)?;
    if header != hash_bytes(bytes).to_le_bytes() {
        return None;
    }
    bincode::options()
        .with_limit(MAX_MESSAGE_BYTES as u64)
        .deserialize(bytes)
        .ok()
}

impl Cache {
    pub(super) fn open(file: &Path, binaries: &[PathBuf]) -> Option<Self> {
        static SCANNED: AtomicBool = AtomicBool::new(false);
        stamp(&broker_exe())?;
        let file = file.with_file_name("ofx-descriptions-v1.bin");
        let saved = read(&file);
        if saved
            .as_ref()
            .is_none_or(|saved| saved.env.iter().any(|(key, _)| key == gpu::ADAPTER_ENV))
        {
            gpu::await_adapter();
        }
        let build = HOST.to_owned();
        let mut env = gpu::broker_env();
        for key in [gpu::GPU_ENV, gpu::ADAPTER_ENV, "LUMIT_FLUTTER_ADAPTER"] {
            if let Ok(value) = std::env::var(key) {
                env.push((key.to_owned(), value));
            }
        }
        let rescan = SCANNED.swap(true, Ordering::Relaxed);
        let mut catalogue = saved
            .filter(|saved| saved.build == build && saved.env == env)
            .unwrap_or_else(|| Catalogue {
                build,
                env,
                entries: BTreeMap::new(),
            });
        let before = catalogue.entries.len();
        let requested: BTreeSet<_> = binaries.iter().collect();
        catalogue.entries.retain(|path, entry| {
            requested.contains(path) != rescan && stamp(path) == Some(entry.binary)
        });
        let changed = before != catalogue.entries.len();
        Some(Self {
            file,
            catalogue,
            changed,
        })
    }

    pub(super) fn restore(&self, binary: &Path) -> Option<Broker> {
        let entry = self.catalogue.entries.get(binary)?;
        Broker::parked(
            BrokerConfig::new(binary, SCAN_FRAME),
            entry.plugins.clone(),
            entry.refused.clone(),
            entry.paths.clone(),
        )
        .ok()
    }

    pub(super) fn record(&mut self, path: &Path, broker: &Broker, before: Option<(u64, u128)>) {
        let Some(binary) = before else { return };
        if stamp(path) != before || broker.descriptors().is_empty() {
            return;
        }
        self.catalogue.entries.insert(
            path.to_owned(),
            Description {
                binary,
                plugins: broker.shared_descriptors(),
                paths: broker.paths.clone(),
                refused: broker.refused().to_vec(),
            },
        );
        self.changed = true;
    }

    pub(super) fn save(&mut self) {
        if !std::mem::take(&mut self.changed) {
            return;
        }
        let Ok(bytes) = bincode::options()
            .with_limit(MAX_MESSAGE_BYTES as u64 - 8)
            .serialize(&self.catalogue)
        else {
            return;
        };
        if let Some(parent) = self.file.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let temp = self
            .file
            .with_extension(format!("{}.tmp", uuid::Uuid::now_v7()));
        let data = [hash_bytes(&bytes).to_le_bytes().as_slice(), &bytes].concat();
        if std::fs::write(&temp, data)
            .and_then(|()| std::fs::rename(&temp, &self.file))
            .is_err()
        {
            let _ = std::fs::remove_file(temp);
        }
    }
}

pub(super) fn forget(file: &Path, binary: &Path) {
    let file = file.with_file_name("ofx-descriptions-v1.bin");
    let Some(mut catalogue) = read(&file) else {
        return;
    };
    if catalogue.entries.remove(binary).is_some() {
        Cache {
            file,
            catalogue,
            changed: true,
        }
        .save();
    }
}
