//! One pass of the shared gaussian (`fx_blur.wgsl`), dispatched in tiles of
//! rows or columns rather than the usual 8×8 squares.

use super::{blur::BlurParams, FxEngine};
use crate::GpuContext;

/// A workgroup of `fx_blur.wgsl`, as its constants of the same names.
pub(super) const TILE: u32 = 128;
pub(super) const LINES: u32 = 4;

/// The largest power of two about a quarter of sigma, or 0 to sum every tap.
fn block_of(p: &BlurParams) -> f32 {
    let widest = p.sigma * 0.27;
    if p.matte_on != 0.0 || widest < 4.0 {
        return 0.0;
    }
    2f32.powi(widest.log2().floor().min(6.0) as i32)
}

impl FxEngine {
    /// Blur `src` into `dst` along `p.dir`, blending against `orig`, with
    /// `matte` bound as [`Self::dispatch_matted`] binds it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn gaussian_pass(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        orig: &wgpu::Texture,
        matte: Option<&wgpu::Texture>,
        dst: &wgpu::Texture,
        w: u32,
        h: u32,
        p: &BlurParams,
    ) {
        let groups = if p.dir[0] > 0.5 {
            [w.div_ceil(TILE), h.div_ceil(LINES)]
        } else {
            [w.div_ceil(LINES), h.div_ceil(TILE)]
        };
        let block = block_of(p);
        let kernel = if block > 0.0 {
            &self.blur_blocks
        } else {
            &self.blur
        };
        let p = BlurParams { block, ..*p };
        let params = bytemuck::bytes_of(&p);
        self.dispatch_groups(ctx, kernel, src, orig, matte, dst, groups, params);
    }
}
