use crate::GpuContext;

use super::{work_texture, FxEngine};

pub const PASSES: usize = 4;
pub const TAPS: usize = 8;
pub const TABLE: usize = 1024;

#[derive(Debug, Clone)]
pub struct LightRaysOp {
    pub picture: [u32; 4],
    pub source: [f32; 2],
    pub lengths: Vec<f32>,
    pub threshold: f32,
    pub mask: [f32; 2],
    pub colourise: u32,
    pub based_on: u32,
    pub edge: f32,
    pub stops: [[f32; 3]; 7],
    pub at: [f32; 7],
    pub count: u32,
    pub gain: f32,
    pub source_opacity: f32,
    pub rays_opacity: f32,
    pub blend: u32,
    pub mix: f32,
    pub weights: [[f32; TAPS]; PASSES],
    pub scales: [f32; PASSES],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    source: [f32; 2],
    threshold: f32,
    colourise: u32,
    mask: [f32; 2],
    edge: f32,
    based_on: u32,
    gain: f32,
    source_opacity: f32,
    rays_opacity: f32,
    blend: u32,
    mix_amt: f32,
    scale: f32,
    count: u32,
    total: f32,
    inner: [f32; 2],
    outer: [f32; 2],
    weights: [[f32; 4]; 2],
    stops: [[f32; 4]; 7],
    lengths: [[f32; 4]; TABLE / 4],
}

#[derive(Clone, Copy)]
struct Lit {
    from: [u32; 2],
    to: [u32; 2],
}

impl Lit {
    fn at(self) -> [f32; 2] {
        self.from.map(|v| v as f32)
    }

    fn texture(self, ctx: &GpuContext, label: &str) -> wgpu::Texture {
        let side = |i: usize| self.to[i].saturating_sub(self.from[i]).max(1);
        work_texture(ctx, side(0), side(1), label)
    }

    fn thrown(self, source: [f32; 2], times: f32, room: [u32; 2]) -> Self {
        let mut out = self;
        for i in 0..2 {
            let lo = self.from[i] as f32 - 1.0 - source[i];
            let hi = self.to[i] as f32 + 1.0 - source[i];
            let lo = (source[i] + lo.min(lo * times)).floor() - 1.0;
            let hi = (source[i] + hi.max(hi * times)).ceil() + 1.0;
            let most = room[i] as f32;
            out.from[i] = lo.clamp(0.0, most - 1.0) as u32;
            out.to[i] = hi.clamp(1.0, most) as u32;
        }
        out
    }
}

impl FxEngine {
    pub fn light_rays(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        op: &LightRaysOp,
    ) -> wgpu::Texture {
        let fx = self.sampled(ctx);
        let mut stops = [[0.0f32; 4]; 7];
        for (s, (c, at)) in stops.iter_mut().zip(op.stops.iter().zip(op.at)) {
            *s = [c[0], c[1], c[2], at];
        }
        let mut lengths = [[0.0f32; 4]; TABLE / 4];
        for (i, l) in op.lengths.iter().take(TABLE).enumerate() {
            lengths[i / 4][i % 4] = *l;
        }
        let base = Params {
            source: op.source,
            threshold: op.threshold,
            colourise: op.colourise,
            mask: op.mask,
            edge: op.edge,
            based_on: op.based_on,
            gain: op.gain,
            source_opacity: op.source_opacity,
            rays_opacity: op.rays_opacity,
            blend: op.blend,
            mix_amt: op.mix,
            scale: 0.0,
            count: op.count,
            total: 1.0,
            inner: [0.0; 2],
            outer: [0.0; 2],
            weights: [[0.0; 4]; 2],
            stops,
            lengths,
        };
        let mut lit = Lit {
            from: [op.picture[0].min(w - 1), op.picture[1].min(h - 1)],
            to: [op.picture[2].min(w), op.picture[3].min(h)],
        };
        let longest = op.lengths.iter().copied().fold(0.0, f32::max);
        let mut light = lit.texture(ctx, "fx-light-rays-light");
        let start = Params {
            outer: lit.at(),
            ..base
        };
        let bytes = bytemuck::bytes_of(&start);
        fx.run(ctx, &fx.rays_light, [src, src, src], &light, bytes);
        for k in 0..PASSES {
            let wt = op.weights[k];
            let times = (longest * op.scales[k] * (TAPS - 1) as f32).exp();
            let wider = lit.thrown(op.source, times, [w, h]);
            let pass = Params {
                scale: op.scales[k],
                total: wt.iter().sum(),
                inner: lit.at(),
                outer: wider.at(),
                weights: [[wt[0], wt[1], wt[2], wt[3]], [wt[4], wt[5], wt[6], wt[7]]],
                ..base
            };
            let next = wider.texture(ctx, "fx-light-rays-gather");
            let from = [&light, &light, &light];
            fx.run(ctx, &fx.rays_gather, from, &next, bytemuck::bytes_of(&pass));
            ctx.recycle(std::mem::replace(&mut light, next));
            lit = wider;
        }
        let end = Params {
            inner: lit.at(),
            ..base
        };
        let out = work_texture(ctx, w, h, "fx-light-rays-out");
        let bytes = bytemuck::bytes_of(&end);
        fx.run(ctx, &fx.rays_combine, [&light, src, &light], &out, bytes);
        ctx.recycle(light);
        out
    }
}
