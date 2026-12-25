use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use bincode::Options;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use super::{stamp, HOST, SCAN_FRAME};
use crate::describe::PluginDescriptor;
use crate::gpu::{self, GpuApi};
use crate::ipc::broker::{broker_exe, Broker, BrokerConfig};
use crate::ipc::pipe::MAX_MESSAGE_BYTES;
use crate::ipc::shm::hash_bytes;

const FILE: &str = "ofx-descriptions-v2.bin";
const OLD_FILE: &str = "ofx-descriptions-v1.bin";
pub(super) const CARD_WAIT: Duration = Duration::from_secs(10);
pub(super) const LATE_CARD_WAIT: Duration = Duration::from_secs(60);

#[derive(Serialize, Deserialize)]
struct Description {
    binary: (u64, u128),
    #[serde(skip)]
    plugins: Arc<[PluginDescriptor]>,
    lengths: Vec<u64>,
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
    assumed: Option<String>,
    settled: bool,
}

fn env_on(adapter: Option<&str>) -> Vec<(String, String)> {
    let mut env = gpu::broker_env_on(adapter);
    for key in [gpu::GPU_ENV, gpu::ADAPTER_ENV, "LUMIT_FLUTTER_ADAPTER"] {
        if let Ok(value) = std::env::var(key) {
            env.push((key.to_owned(), value));
        }
    }
    env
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
    let mut rest = bytes;
    let mut catalogue: Catalogue = packing().deserialize_from(&mut rest).ok()?;
    let mut spans = Vec::new();
    for length in catalogue.entries.values().flat_map(|entry| &entry.lengths) {
        let (span, after) = rest.split_at_checked(usize::try_from(*length).ok()?)?;
        spans.push(span);
        rest = after;
    }
    let read: Option<Vec<PluginDescriptor>> = spans
        .par_iter()
        .map(|span| packing().deserialize(span).ok())
        .collect();
    let mut plugins = read?.into_iter();
    for entry in catalogue.entries.values_mut() {
        entry.plugins = plugins.by_ref().take(entry.lengths.len()).collect();
    }
    Some(catalogue)
}

fn packing() -> impl Options + Copy {
    bincode::options().with_limit(MAX_MESSAGE_BYTES as u64)
}

fn pack(catalogue: &mut Catalogue) -> Option<Vec<u8>> {
    let packed: Option<Vec<Vec<u8>>> = catalogue
        .entries
        .par_iter()
        .flat_map(|(_, entry)| entry.plugins.par_iter())
        .map(|plugin| packing().serialize(plugin).ok())
        .collect();
    let packed = packed?;
    let mut lengths = packed.iter().map(|plugin| plugin.len() as u64);
    for entry in catalogue.entries.values_mut() {
        entry.lengths = lengths.by_ref().take(entry.plugins.len()).collect();
    }
    let mut data = vec![0; 8];
    packing().serialize_into(&mut data, catalogue).ok()?;
    data.extend(packed.concat());
    let hash = hash_bytes(data.get(8..)?);
    data.get_mut(..8)?.copy_from_slice(&hash.to_le_bytes());
    (data.len() <= MAX_MESSAGE_BYTES).then_some(data)
}

impl Cache {
    pub(super) fn open(file: &Path, binaries: &[PathBuf]) -> Option<Self> {
        static SCANNED: AtomicBool = AtomicBool::new(false);
        stamp(&broker_exe())?;
        let file = file.with_file_name(FILE);
        let saved = read(&file);
        let settled = !gpu::adapter_is_coming();
        let assumed = saved
            .as_ref()
            .filter(|_| !settled)
            .and_then(|saved| saved.env.iter().find(|(key, _)| key == gpu::ADAPTER_ENV))
            .map(|(_, adapter)| adapter.clone());
        let build = HOST.to_owned();
        let env = match &assumed {
            Some(adapter) => env_on(Some(adapter)),
            None if settled => env_on(gpu::adapter()),
            None => env_on(None),
        };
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
            assumed,
            settled,
        })
    }

    pub(super) fn holds(&self, binary: &Path) -> bool {
        self.catalogue.entries.contains_key(binary)
    }

    pub(super) fn settle(&mut self, most: Duration) -> bool {
        if self.settled {
            return true;
        }
        gpu::await_adapter(most);
        self.assumed = None;
        self.settled = true;
        let env = env_on(gpu::adapter());
        let same = env == self.catalogue.env;
        if !same {
            self.catalogue.env = env;
            self.catalogue.entries.clear();
            self.changed = true;
        }
        same
    }

    pub(super) fn settle_later(mut self) {
        if self.settled {
            return;
        }
        let _ = std::thread::Builder::new()
            .name("ofx-card".to_owned())
            .spawn(move || {
                gpu::await_adapter(LATE_CARD_WAIT);
                if gpu::adapter().is_some() && !self.settle(Duration::ZERO) {
                    self.save();
                    super::follow_gpu_setting();
                }
            });
    }

    pub(super) fn restore(&self, binary: &Path) -> Option<Broker> {
        let entry = self.catalogue.entries.get(binary)?;
        let mut config = BrokerConfig::new(binary, SCAN_FRAME);
        if let Some(adapter) = &self.assumed {
            config.env = gpu::broker_env_on(Some(adapter));
        }
        Broker::parked(
            config,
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
                lengths: Vec::new(),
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
        let Some(data) = pack(&mut self.catalogue) else {
            return;
        };
        if let Some(parent) = self.file.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let temp = self
            .file
            .with_extension(format!("{}.tmp", uuid::Uuid::now_v7()));
        if std::fs::write(&temp, data)
            .and_then(|()| std::fs::rename(&temp, &self.file))
            .is_err()
        {
            let _ = std::fs::remove_file(temp);
        }
        let _ = std::fs::remove_file(self.file.with_file_name(OLD_FILE));
    }
}

pub(super) fn forget(file: &Path, binary: &Path) {
    let file = file.with_file_name(FILE);
    let Some(mut catalogue) = read(&file) else {
        return;
    };
    if catalogue.entries.remove(binary).is_some() {
        Cache {
            file,
            catalogue,
            changed: true,
            assumed: None,
            settled: true,
        }
        .save();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::describe::Context;

    fn plugin(name: &str) -> PluginDescriptor {
        PluginDescriptor {
            identifier: name.to_owned(),
            version: (1, 2),
            grouping: "Filter/Test".to_owned(),
            label: name.to_uppercase(),
            contexts: vec![Context::Filter],
            params: Vec::new(),
            clips: Vec::new(),
            temporal: false,
            render_thread_safety: None,
        }
    }

    fn entry(names: &[&str]) -> Description {
        Description {
            binary: (3, 4),
            plugins: names.iter().map(|name| plugin(name)).collect(),
            lengths: Vec::new(),
            paths: vec![None; names.len()],
            refused: vec!["no".to_owned()],
        }
    }

    #[test]
    fn each_bundle_gets_its_own_plugins_back_and_a_damaged_file_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join(FILE);
        let old = folder.path().join(OLD_FILE);
        std::fs::write(&old, b"old").unwrap();
        let entries = [
            ("a", entry(&["one", "two", "three"])),
            ("b", entry(&[])),
            ("c", entry(&["four"])),
        ];
        Cache {
            file: file.clone(),
            catalogue: Catalogue {
                build: "build".to_owned(),
                env: vec![("key".to_owned(), "value".to_owned())],
                entries: entries.map(|(path, entry)| (path.into(), entry)).into(),
            },
            changed: true,
            assumed: None,
            settled: true,
        }
        .save();
        assert!(!old.exists());
        let names = |path: &str| -> Vec<String> {
            let saved = read(&file).unwrap();
            let entry = saved.entries.get(Path::new(path)).unwrap();
            assert_eq!(entry.binary, (3, 4));
            assert_eq!(entry.refused, ["no"]);
            let plugins = entry.plugins.iter();
            plugins.map(|plugin| plugin.label.clone()).collect()
        };
        assert_eq!(names("a"), ["ONE", "TWO", "THREE"]);
        assert!(names("b").is_empty());
        assert_eq!(names("c"), ["FOUR"]);

        forget(&file, Path::new("a"));
        assert_eq!(names("c"), ["FOUR"]);
        assert_eq!(read(&file).unwrap().entries.len(), 2);

        let good = std::fs::read(&file).unwrap();
        for at in [0, 8, good.len() - 1] {
            let mut bad = good.clone();
            *bad.get_mut(at).unwrap() ^= 1;
            std::fs::write(&file, bad).unwrap();
            assert!(read(&file).is_none());
        }
        std::fs::write(&file, good.get(..good.len() - 1).unwrap()).unwrap();
        assert!(read(&file).is_none());
        std::fs::write(&file, b"short").unwrap();
        assert!(read(&file).is_none());
    }
}
