use std::path::Path;
use std::sync::Arc;

use lumit_core::planes::PlaneTask;

use super::{PlaneJob, PlaneKey, PlaneRun, PlaneSettings};

pub(super) fn identity(task: PlaneTask, model: u32, provider: &str) -> [u8; 32] {
    match task {
        PlaneTask::Depth => lumit_ml::depth::identity_on(super::depth_family(model), provider),
        PlaneTask::Matte => lumit_ml::matte::identity_on(super::matte_arch(model), provider),
    }
    .unwrap_or_default()
}

impl PlaneSettings {
    pub(super) fn on_the_other_provider(self) -> Option<Self> {
        let provider = lumit_ml::runtime::other_provider()?;
        Some(PlaneSettings {
            identity: identity(self.task, self.arch, provider),
            provider: super::provider_code(provider),
            ..self
        })
    }
}

pub(crate) fn filed(dir: &Path, job: &PlaneJob) -> Option<PlaneKey> {
    let key = job.key?;
    let other = job
        .settings
        .on_the_other_provider()
        .map(|settings| PlaneKey {
            run: PlaneKey::run_of(settings),
            ..key
        });
    let names = || std::iter::once(key).chain(other);
    crate::sidecar::newest(dir, names().map(|key| (key, key.file_name()))).or_else(|| {
        let older = names().filter_map(PlaneKey::older);
        crate::sidecar::newest(dir, older.map(|key| (key, key.file_name())))
    })
}

pub(crate) fn read(job: &PlaneJob) -> Option<Arc<PlaneRun>> {
    let dir = super::cache_dir()?;
    super::shared::read(&dir, filed(&dir, job)?)
}
