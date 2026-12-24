use super::{work_texture, FxEngine};
use crate::GpuContext;

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct KaleidoscopeOp {
    pub centre: [f32; 2],
    pub step: f32,
    pub turn: f32,
    pub frame: [f32; 4],
    pub slice: f32,
    pub reach: f32,
    pub mix: f32,
    pub edge: u32,
}

impl FxEngine {
    pub fn kaleidoscope(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        op: &KaleidoscopeOp,
    ) -> wgpu::Texture {
        let out = work_texture(ctx, w, h, "fx-kaleidoscope-out");
        let p = bytemuck::bytes_of(op);
        self.dispatch(ctx, &self.kaleidoscope, src, src, &out, w, h, p);
        out
    }
}
