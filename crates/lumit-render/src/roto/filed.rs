use std::path::Path;

use lumit_core::roto::RotoSettings;
use lumit_ml::manifest::Task;

use super::{RotoJob, RotoKey};

pub(crate) fn filed(dir: &Path, job: &RotoJob) -> Option<RotoKey> {
    let key = job.key?;
    let other = lumit_ml::runtime::other_provider()
        .filter(|_| job.settings.segments())
        .map(|provider| {
            let identity = lumit_ml::store::installed_identity_on(Task::Segmentation, provider);
            let settings = RotoSettings {
                identity: identity.unwrap_or_default(),
                ..job.settings
            };
            RotoKey {
                run: RotoKey::run_of(&job.block, settings),
                ..key
            }
        });
    let names = std::iter::once(key).chain(other);
    crate::sidecar::newest(dir, names.map(|key| (key, key.file_name())))
}
