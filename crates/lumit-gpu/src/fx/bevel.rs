use super::blur::BlurOp;
use super::{work_texture, FxEngine};
use crate::GpuContext;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BevelOp {
    pub light: [f32; 3],
    pub gain: f32,
    pub highlight: [f32; 4],
    pub shadow: [f32; 4],
    pub reach: i32,
    pub ramp: f32,
    pub bias: f32,
    pub height_blur_px: f32,
    pub chisel: bool,
    pub pillow: bool,
    pub inside: bool,
    pub outside: bool,
    pub softness_px: f32,
    pub mix: f32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniform {
    light: [f32; 4],
    highlight: [f32; 4],
    shadow: [f32; 4],
    ramp: f32,
    bias: f32,
    inside: f32,
    outside: f32,
    mix_amt: f32,
    reach: i32,
    pillow: u32,
    _pad: u32,
}

impl FxEngine {
    pub fn bevel_emboss(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        op: &BevelOp,
    ) -> wgpu::Texture {
        let [lx, ly, lz] = op.light;
        let uniform = Uniform {
            light: [lx, ly, lz, op.gain],
            highlight: op.highlight,
            shadow: op.shadow,
            ramp: op.ramp,
            bias: op.bias,
            inside: f32::from(op.inside),
            outside: f32::from(op.outside),
            mix_amt: op.mix,
            reach: op.reach,
            pillow: u32::from(op.pillow),
            _pad: 0,
        };
        let params = bytemuck::bytes_of(&uniform);
        let soften = |tex: &wgpu::Texture, radius_px: f32, edge: u32| {
            let op = BlurOp {
                radius_px,
                edge,
                mix: 1.0,
            };
            self.blur(ctx, tex, w, h, None, &op)
        };
        let height = if op.chisel {
            let near = work_texture(ctx, w, h, "fx-bevel-nearest");
            self.dispatch(ctx, &self.bevel_nearest, src, src, &near, w, h, params);
            let ramp = work_texture(ctx, w, h, "fx-bevel-ramp");
            self.dispatch(ctx, &self.bevel_ramp, src, &near, &ramp, w, h, params);
            ctx.recycle(near);
            let height = soften(&ramp, op.height_blur_px, 1);
            ctx.recycle(ramp);
            height
        } else {
            soften(src, op.height_blur_px, 0)
        };
        let mut paint = work_texture(ctx, w, h, "fx-bevel-shade");
        self.dispatch(ctx, &self.bevel_shade, src, &height, &paint, w, h, params);
        ctx.recycle(height);
        if op.softness_px > 0.0 {
            let soft = soften(&paint, op.softness_px, 1);
            ctx.recycle(std::mem::replace(&mut paint, soft));
        }
        let out = work_texture(ctx, w, h, "fx-bevel-out");
        self.dispatch(ctx, &self.bevel_combine, src, &paint, &out, w, h, params);
        ctx.recycle(paint);
        out
    }
}
