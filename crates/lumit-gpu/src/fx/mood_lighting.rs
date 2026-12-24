use crate::GpuContext;

use super::{stylise::MoodLightingOp, FxEngine};

impl FxEngine {
    pub fn mood_lighting(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        matte: Option<&wgpu::Texture>,
        op: &MoodLightingOp,
    ) -> wgpu::Texture {
        self.mood_lighting_in(ctx, src, w, h, matte, op, [0; 2])
    }
}
