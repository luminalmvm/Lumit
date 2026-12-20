use super::*;

pub struct FrameNamer {
    doc: Arc<Document>,
    probes: RefCell<Probes>,
}

impl HeadlessRenderer {
    #[must_use]
    pub fn frame_namer(&self, doc: &Arc<Document>) -> FrameNamer {
        FrameNamer {
            doc: Arc::clone(doc),
            probes: RefCell::new(
                self.probes
                    .try_borrow()
                    .map(|p| p.clone())
                    .unwrap_or_default(),
            ),
        }
    }
}

impl FrameNamer {
    #[must_use]
    pub fn base_name(&self, comp_id: Uuid, frame: u64, quality: Quality) -> Option<u128> {
        let comp = self.doc.comp(comp_id)?;
        let _memo = lumit_eval::key_memo::KeyMemo::enter();
        crate::cache::frame_key(
            &self.doc,
            comp,
            frame as usize,
            quality,
            &ProbeView {
                doc: &self.doc,
                probes: &self.probes,
            },
        )
    }
}
