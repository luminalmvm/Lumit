use super::*;

impl PlaneSettings {
    #[must_use]
    pub fn of(fx: &EffectInstance) -> Option<Self> {
        let task = lumit_core::planes::task_of(fx)?;
        let rows = lumit_core::planes::PlaneSettings::of(fx);
        Some(PlaneSettings {
            task,
            arch: rows.model,
            identity: filed::identity(task, rows.model, lumit_ml::runtime::provider()),
            provider: provider_code(lumit_ml::runtime::provider()),
            downsample: rows.detail,
        })
    }

    fn feed(&self, h: &mut blake3::Hasher) {
        h.update(&[self.task.tag()]);
        h.update(&self.arch.to_le_bytes());
        h.update(&self.identity);
        h.update(&self.provider.to_le_bytes());
        h.update(&self.downsample.to_le_bytes());
    }
}

impl PlaneKey {
    #[must_use]
    pub fn new(fingerprint: &Fingerprint, settings: PlaneSettings) -> Self {
        let mut h = blake3::Hasher::new();
        h.update(b"lumit-planes/media/");
        h.update(&fingerprint.size.to_le_bytes());
        h.update(fingerprint.head_tail_hash.as_bytes());
        Self::named(&h, settings)
    }

    #[must_use]
    pub fn rendered(doc: Uuid, instance: Uuid, comp: Uuid, settings: PlaneSettings) -> Self {
        let mut h = blake3::Hasher::new();
        h.update(b"lumit-planes/comp/");
        h.update(instance.as_bytes());
        h.update(comp.as_bytes());
        let older = Self::named(&h, settings).media;
        h.update(doc.as_bytes());
        PlaneKey {
            rendered: Some((older, comp)),
            ..Self::named(&h, settings)
        }
    }

    pub(super) fn older(self) -> Option<Self> {
        self.rendered.map(|(media, _)| PlaneKey { media, ..self })
    }

    fn named(media_hash: &blake3::Hasher, settings: PlaneSettings) -> Self {
        let mut media = [0u8; 16];
        media.copy_from_slice(&media_hash.finalize().as_bytes()[..16]);
        PlaneKey {
            media,
            run: Self::run_of(settings),
            rendered: None,
        }
    }

    pub(super) fn run_of(settings: PlaneSettings) -> [u8; 16] {
        let mut h = blake3::Hasher::new();
        h.update(b"lumit-planes/run/");
        h.update(&FORMAT_VERSION.to_le_bytes());
        h.update(&TIER_VERSION.to_le_bytes());
        settings.feed(&mut h);
        let mut run = [0u8; 16];
        run.copy_from_slice(&h.finalize().as_bytes()[..16]);
        run
    }

    pub(super) fn prefix(&self) -> String {
        self.media.iter().map(|b| format!("{b:02x}")).collect()
    }

    pub(crate) fn file_name(&self) -> String {
        let run: String = self.run.iter().map(|b| format!("{b:02x}")).collect();
        format!("{}-{run}.lpln", self.prefix())
    }
}
