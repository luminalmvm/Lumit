use super::{host_build, stamp, PluginDescriptor};
use crate::gpu::{self, GpuApi};
use crate::ipc::broker::Broker;
use bincode::Options;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct Description {
    stamp: (u64, u128),
    pub plugins: Vec<PluginDescriptor>,
    pub paths: Vec<Option<GpuApi>>,
    pub refused: Vec<String>,
}

#[derive(Deserialize, Serialize)]
pub(super) struct Descriptions {
    host: String,
    gpu: Vec<(String, String)>,
    bundles: BTreeMap<PathBuf, Description>,
    #[serde(skip)]
    changed: bool,
}

impl Descriptions {
    pub fn load(file: &Path) -> Self {
        let host = host_build();
        let mut gpu = gpu::broker_env();
        for key in [gpu::GPU_ENV, gpu::ADAPTER_ENV] {
            if !gpu.iter().any(|(name, _)| name == key) {
                if let Ok(value) = std::env::var(key) {
                    gpu.push((key.to_owned(), value));
                }
            }
        }
        gpu.sort();
        std::fs::File::open(file)
            .ok()
            .and_then(|f| {
                codec()
                    .deserialize_from::<_, Self>(std::io::BufReader::new(f))
                    .ok()
            })
            .filter(|old| old.host == host && old.gpu == gpu)
            .unwrap_or_else(|| Self {
                host,
                gpu,
                bundles: BTreeMap::new(),
                changed: false,
            })
    }

    pub fn get(&self, binary: &Path) -> Option<&Description> {
        let entry = self.bundles.get(binary)?;
        (stamp(binary)? == entry.stamp).then_some(entry)
    }

    pub fn note(&mut self, binary: &Path, broker: &Broker) {
        if let Some(stamp) = stamp(binary) {
            self.bundles.insert(
                binary.to_owned(),
                Description {
                    stamp,
                    plugins: broker.descriptors().to_vec(),
                    paths: broker.paths.clone(),
                    refused: broker.refused().to_vec(),
                },
            );
            self.changed = true;
        }
    }

    pub fn finish(mut self, file: &Path, binaries: &[PathBuf]) {
        let before = self.bundles.len();
        self.bundles.retain(|path, _| binaries.contains(path));
        if !self.changed && before == self.bundles.len() {
            return;
        }
        let Some(dir) = file.parent() else { return };
        if std::fs::create_dir_all(dir).is_err() {
            return;
        }
        let tmp = file.with_extension(format!("{}.tmp", uuid::Uuid::now_v7()));
        let write = || -> std::io::Result<()> {
            use std::io::Write;
            let mut writer = std::io::BufWriter::new(std::fs::File::create_new(&tmp)?);
            codec()
                .serialize_into(&mut writer, &self)
                .map_err(std::io::Error::other)?;
            writer.flush()?;
            drop(writer);
            std::fs::rename(&tmp, file)
        };
        if write().is_err() {
            let _ = std::fs::remove_file(tmp);
        }
    }
}

fn codec() -> impl Options {
    bincode::DefaultOptions::new().with_limit(128 << 20)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discover::SCAN_FRAME;
    use crate::ipc::broker::BrokerConfig;

    #[test]
    fn restores_a_description_without_starting_a_child_and_rechecks_changed_files(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("descriptions.bin");
        let binary = dir.path().join("test.ofx");
        std::fs::write(&binary, b"first")?;
        let mut broker = Broker::parked(BrokerConfig::new(&binary, SCAN_FRAME))?;
        let plugin = PluginDescriptor {
            identifier: "test.cache".into(),
            label: "Cached effect".into(),
            version: (1, 0),
            grouping: "Test".into(),
            contexts: vec![crate::describe::Context::Filter],
            params: vec![],
            clips: vec![],
            temporal: true,
            render_thread_safety: None,
        };
        broker.restore_description(vec![plugin], vec![None], vec!["unsupported context".into()]);
        let mut cache = Descriptions::load(&file);
        cache.note(&binary, &broker);
        cache.finish(&file, std::slice::from_ref(&binary));
        let cache = Descriptions::load(&file);
        let entry = cache.get(&binary).ok_or("missing persisted description")?;
        assert_eq!(entry.plugins[0].identifier, "test.cache");
        assert_eq!(entry.refused, ["unsupported context"]);
        assert!(broker.is_parked());
        std::fs::write(&binary, b"replacement")?;
        assert!(cache.get(&binary).is_none());
        std::fs::write(&file, b"incomplete")?;
        assert!(Descriptions::load(&file).bundles.is_empty());
        Ok(())
    }
}
