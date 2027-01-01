use std::sync::Arc;

use super::Realiser;
use crate::decode::{neighbour_fields, FlowFieldData};
use crate::draw::{CompLayerDraw, DrawSource};
use lumit_core::fx::temporal::FlowWant;

impl Realiser<'_> {
    /// **Motion measured between two composites** (docs/08 §3.2): the
    /// picture this layer's effects run on, and the same picture built again at
    /// each neighbour time ([`CompLayerDraw::flow_below`]).
    ///
    /// Returns the neighbour pictures and the fields measured against them, in
    /// the same shape a footage layer's decoded neighbours and fields arrive in
    /// — so nothing downstream knows where they came from. Both halves matter:
    /// Motion blur reads only the field, Datamosh also drags the `-1`
    /// picture along it, and the contract that each consumer gets the
    /// measurement it asked for holds here because the builder emitted one
    /// entry per offset the stack wanted.
    ///
    /// Empty in, empty out — and empty is the common case, so an ordinary
    /// frame does not reach the flow engine at all.
    #[allow(clippy::type_complexity)]
    pub(super) fn measure_below_flow(
        &self,
        l: &CompLayerDraw,
        now: &wgpu::Texture,
        width: u32,
        height: u32,
        background: [f64; 4],
    ) -> (Vec<(i32, wgpu::Texture)>, Vec<(i32, wgpu::Texture)>) {
        let mut neighbours = Vec::with_capacity(l.flow_below.len());
        let mut fields = Vec::with_capacity(l.flow_below.len());
        let asked = |side: i32| {
            let mut every = l.flow_below.iter().flat_map(|(.., measure)| measure);
            every.any(|&(under, want)| under == side && want != FlowWant::Still)
        };
        let drawn = l
            .flow_below
            .iter()
            .filter(|(_, draws, ..)| !draws.is_empty());
        for (offset, draws, camera, measure) in drawn {
            let then = self.realise_moment(*camera, (width, height), background, draws);
            // Only an offset a flow consumer asked for is measured. An Echo
            // or a plugin reads the neighbour picture and nothing more. A
            // field measured on the other side of the frame is turned round.
            for &(under, want) in measure {
                let field = match under == *offset && want != FlowWant::Still {
                    true => {
                        let ahead = asked(-offset).then(|| offset.unsigned_abs().into());
                        self.rebuilt_field([now, &then], ahead)
                    }
                    false => self.field_to(now, &then, under != *offset, want),
                };
                fields.extend(field.map(|field| (under, field)));
            }
            neighbours.push((*offset, then));
        }
        (neighbours, fields)
    }

    /// Motion between two rebuilt pictures. Both ways are measured and kept
    /// where a frame `ahead` frames on asks for this pair the other way round.
    fn rebuilt_field(
        &self,
        between: [&wgpu::Texture; 2],
        ahead: Option<u64>,
    ) -> Option<wgpu::Texture> {
        let [now, then] = between;
        let carried = between.map(|t| self.fx_cache.borrow().carries(t));
        if carried != [true; 2] {
            return self.measure_flow(now, then, 1.0);
        }
        let known = self.flow?.borrow_mut().neighbours.field((now, then), 1.0);
        if known.is_some() {
            return known;
        }
        let (on, back) = match ahead {
            Some(_) => {
                let set = neighbour_fields::settings();
                let both = |engine: &mut lumit_flow::FlowEngine| {
                    engine.fields_both_ways(&self.ctx, between, &set)
                };
                self.measuring(both).map(|(on, back)| (on, Some(back)))?
            }
            None => (self.measure_flow(now, then, 1.0)?, None),
        };
        let mut held = self.flow?.borrow_mut();
        let store = &mut held.neighbours;
        if let Some((back, frames)) = back.zip(ahead) {
            store.keep_rebuilt(&self.ctx, [then, now], (&back, 1.0), frames);
        }
        store.keep_rebuilt(&self.ctx, between, (&on, 1.0), 0);
        Some(on)
    }

    pub(super) fn measure_flow(
        &self,
        a: &wgpu::Texture,
        b: &wgpu::Texture,
        scale: f32,
    ) -> Option<wgpu::Texture> {
        let set = neighbour_fields::settings();
        self.measuring(|engine| engine.field_texture(&self.ctx, a, b, &set, scale))
    }

    // Half resolution (docs/impl/optical-flow.md §1): a wider patch relative to
    // repeating detail, at a quarter of the cost. One setting for both is also
    // what keeps a composite measured the way footage is.
    fn measuring<T>(
        &self,
        measure: impl FnOnce(&mut lumit_flow::FlowEngine) -> Option<T>,
    ) -> Option<T> {
        let cell = self.flow?;
        let mut held = cell.borrow_mut();
        let engine = held.engine.get_or_insert_with(|| {
            lumit_flow::FlowEngine::with_context(&self.ctx).stopping(crate::cancel::requested)
        });
        measure(engine)
    }

    /// The field a footage layer's decode handed over for the neighbour at
    /// `offset`, at the size it was filed at: the layer's raster for Motion
    /// blur and Datamosh, which only bind one that matches it, the measured
    /// size for Denoise. The confidence rides in the .z channel (FX-19).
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
        let (now, share) = match field {
            FlowFieldData::Measured(f) => return upload(f),
            FlowFieldData::From(now, share) => (now, *share),
        };
        let (_, then, w, h) = l.neighbours.iter().find(|n| n.0 == offset)?;
        let picture = |rgba: &Arc<Vec<u8>>| {
            self.kept_source(l, (&Arc::clone(rgba).into(), None), *w, *h, false)
        };
        let (from, to) = (picture(now), picture(then));
        let store = || self.flow?.try_borrow_mut().ok();
        if let Some(field) = store().and_then(|mut f| f.neighbours.field((&from, &to), share)) {
            return Some(field);
        }
        let field = match self.measure_flow(&from, &to, share) {
            Some(field) => field,
            None if self.measures_on_card() => return None,
            None => {
                let DrawSource::Pixels { format, .. } = &l.source else {
                    return None;
                };
                let size = (*w as usize, *h as usize);
                let leg = neighbour_fields::on_processor(*format, now, then, size);
                upload(leg.scaled(share).as_ref().unwrap_or(&leg))?
            }
        };
        if let Some(mut flow) = store() {
            flow.neighbours
                .keep_field(&self.ctx, [&from, &to], (&field, share));
        }
        Some(field)
    }

    fn measures_on_card(&self) -> bool {
        self.flow
            .and_then(|f| f.try_borrow().ok()?.engine.as_ref().map(|e| e.on_card()))
            .unwrap_or(false)
    }
}
