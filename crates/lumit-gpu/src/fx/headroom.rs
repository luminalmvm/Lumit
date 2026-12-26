use std::sync::Arc;

use super::FxEngine;
use crate::{GpuContext, WORKING_FORMAT};

const ADD: u32 = 6;

impl FxEngine {
    pub fn lend_headroom(&mut self, wide: Arc<Self>) {
        self.headroom = Some(wide);
    }

    pub(crate) fn return_headroom(&mut self) {
        self.headroom = None;
    }

    pub fn with_headroom<T>(&self, ctx: &GpuContext, draw: impl FnOnce(&Self) -> T) -> T {
        match &self.headroom {
            Some(wide) if ctx.working() == wgpu::TextureFormat::Rgba8Unorm => {
                ctx.set_working_bits(16);
                let drawn = draw(wide);
                ctx.set_working_bits(8);
                drawn
            }
            _ => draw(self),
        }
    }

    #[must_use]
    pub fn at_working_depth(&self, ctx: &GpuContext, tex: wgpu::Texture) -> wgpu::Texture {
        if tex.format() != WORKING_FORMAT || ctx.working() != wgpu::TextureFormat::Rgba8Unorm {
            return tex;
        }
        self.blend_mix(ctx, &tex, &tex, tex.width(), tex.height(), ADD, 0.0)
    }
}
