use super::{composite_scale, HeadlessRenderer, ProbeView};
use lumit_core::model::Document;
use std::sync::Arc;
use uuid::Uuid;

impl HeadlessRenderer {
    #[must_use]
    pub fn effects_preparing(&self) -> bool {
        self.parts.as_ref().is_some_and(|parts| {
            parts
                .fx_all()
                .any(lumit_gpu::fx::FxEngine::effects_preparing)
        })
    }

    pub fn aside(&mut self, aside: bool) {
        lumit_media::aside(aside);
        if let Some(parts) = self.parts.as_ref() {
            parts.fx_cache.borrow_mut().set_aside(aside);
        }
    }

    pub fn file_repeated_effect_outputs(&mut self, on: bool) {
        let on = on && cfg!(not(target_arch = "wasm32"));
        if let Some(parts) = self.parts.as_ref() {
            parts.fx_cache.borrow_mut().file_repeats(on);
        }
    }

    pub(crate) fn drawn_again(&mut self, again: bool) {
        if let Some(parts) = self.parts.as_ref() {
            parts.fx_cache.borrow_mut().drawn_again(again);
        }
    }

    #[must_use]
    pub fn recomposites(
        &self,
        doc: &Arc<Document>,
        comp_id: Uuid,
        frame: u64,
        quality: crate::plan::Quality,
    ) -> bool {
        let (Some(parts), Some(comp)) = (self.parts.as_ref(), doc.comp(comp_id)) else {
            return false;
        };
        let t = comp.frame_rate.seconds_at(frame);
        let samples = self
            .gpu
            .sample_count(doc.anti_aliasing.samples_for(comp.width, comp.height));
        let probes = ProbeView {
            doc,
            probes: &self.probes,
        };
        let colour = self.colour.frame_identity();
        let keys = crate::cache::NestedKeys::new(doc, &probes, quality, true, colour);
        let (asked, missed) = (std::cell::Cell::new(false), std::cell::Cell::new(false));
        let held = |read: &Arc<Document>,
                    nested: &lumit_core::model::Composition,
                    lt: f64,
                    inputs: Option<&lumit_core::model::EffectInstance>,
                    chain: &[f32]| {
            let scale = chain.iter().fold(composite_scale(quality), |s, k| s * k);
            let found = crate::cache::NestedKeyer::nested_key_with(&keys, read, nested, lt, inputs)
                .is_some_and(|key| {
                    let key = crate::fxops::nested_texture_key(key, scale, samples);
                    parts.fx_cache.borrow_mut().holds_nested(key)
                });
            asked.set(true);
            missed.set(missed.get() || !found);
            found
        };
        let jobs =
            crate::plan::planned(doc, Some(doc), comp, t, quality, &probes, Some(&held), None);
        let decoded = jobs.is_empty()
            || self.retained.as_ref().is_some_and(|r| {
                r.comp == comp_id && r.frame == frame && crate::plan::same_decode(&r.jobs, &jobs)
            });
        asked.get() && !missed.get() && decoded
    }
}
