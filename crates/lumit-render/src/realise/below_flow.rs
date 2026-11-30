use super::Realiser;
use crate::draw::CompLayerDraw;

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
        for (offset, draws, camera, measure) in &l.flow_below {
            let then = self.realise(*camera, width, height, background, draws);
            self.ctx.flush_paced();
            // Only an offset a flow consumer asked for is measured. An Echo
            // or a plugin reads the neighbour picture and nothing more. A
            // field measured on the other side of the frame is turned round.
            if let Some((under, want)) = *measure {
                if let Some(field) = self.field_to(now, &then, under != *offset, want) {
                    fields.push((under, field));
                }
            }
            neighbours.push((*offset, then));
        }
        (neighbours, fields)
    }

    pub(super) fn measure_flow(
        &self,
        a: &wgpu::Texture,
        b: &wgpu::Texture,
        turned: bool,
    ) -> Option<wgpu::Texture> {
        let cell = self.flow?;
        // The solver reads these two pictures on an encoder of its own, and a
        // command that has not been submitted has not run.
        self.ctx.flush();
        let mut held = cell.borrow_mut();
        let engine = held.engine.get_or_insert_with(|| {
            lumit_flow::FlowEngine::with_context(&self.ctx).stopping(crate::cancel::requested)
        });
        // Half resolution, the same working size the decode worker measures an
        // effect's motion at and for its reasons (docs/impl/optical-flow.md §1):
        // a wider patch relative to repeating detail, at a quarter of the cost.
        // Sharing that setting is also what keeps a composite measured the way
        // footage is, rather than by a second rule nobody wrote down.
        let set = lumit_flow::FlowSettings {
            divisor: 2,
            ..lumit_flow::FlowSettings::default()
        };
        let (fwd, bwd) = engine.flow_pair_textures(a, b, &set)?;
        // The forward–backward confidence the streak is steered by (FX-19), and
        // the field brought up to the raster the effect runs on — the same two
        // deterministic functions the decode path applies to a measured pair, so
        // a composite's field and a footage layer's are the same kind of thing.
        let conf = lumit_flow::confidence(&fwd, &bwd);
        let (w, h) = (a.width(), a.height());
        let (mut u, mut v, c) = lumit_flow::field_to_size(&fwd, &conf, w as usize, h as usize);
        if turned {
            u.iter_mut().chain(v.iter_mut()).for_each(|x| *x = -*x);
        }
        Some(lumit_gpu::fx::common::upload_flow_field(
            &self.ctx, &u, &v, &c, w, h,
        ))
    }
}
