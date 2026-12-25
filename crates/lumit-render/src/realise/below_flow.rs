use std::sync::Arc;

use super::Realiser;
use crate::decode::{neighbour_fields, FlowFieldData};
use crate::draw::{CompLayerDraw, DrawSource};
use lumit_core::fx::temporal::FlowWant;

impl Realiser<'_> {
    pub(super) fn decoded_field(
        &self,
        l: &CompLayerDraw,
        offset: i32,
        field: &FlowFieldData,
    ) -> Option<wgpu::Texture> {
        let upload = |f: &lumit_flow::chain::Leg| {
            let (w, h) = (f.w as u32, f.h as u32);
            (w > 0 && h > 0)
                .then(|| lumit_gpu::fx::common::upload_flow_texels(&self.ctx, &f.texels, w, h))
        };
        let now = match field {
            FlowFieldData::Measured(f) => return upload(f),
            FlowFieldData::From(now) => now,
        };
        let (_, then, w, h) = l.neighbours.iter().find(|n| n.0 == offset)?;
        let DrawSource::Pixels { format, colour_space, .. } = &l.source else { return None; };
        let picture = |rgba: &Arc<Vec<u8>>| {
            self.kept_source(&Arc::clone(rgba).into(), *w, *h, *format, colour_space, false,
                |pixels, w, h| self.upload_source(pixels, w, h, *format, colour_space,false))
        };
        let (from, to) = (picture(now), picture(then));
        let store = || self.flow?.try_borrow_mut().ok();
        if let Some(field) = store().and_then(|mut f| f.neighbours.field(&from, &to)) {
            return Some(field);
        }
        let field = match self.measure_flow(&from, &to, false) {
            Some(field) => field,
            None if self.measures_on_card() => return None,
            None => {
                let DrawSource::Pixels { format, .. } = &l.source else {
                    return None;
                };
                let size = (*w as usize, *h as usize);
                upload(&neighbour_fields::on_processor(*format, now, then, size))?
            }
        };
        if let Some(mut flow) = store() {
            flow.neighbours.keep_field(&self.ctx, [&from, &to], &field);
        }
        Some(field)
    }

    fn measures_on_card(&self) -> bool {
        self.flow
            .and_then(|f| f.try_borrow().ok()?.engine.as_ref().map(|e| e.on_card()))
            .unwrap_or(false)
    }
}
