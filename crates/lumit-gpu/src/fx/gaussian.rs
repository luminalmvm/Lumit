//! One pass of the shared gaussian (`fx_blur.wgsl`), dispatched in tiles of
//! rows or columns rather than the usual 8×8 squares.

use super::{
    blur::{BlurParams, DirBlurOp},
    overwrite_texture, FxEngine,
};
use crate::GpuContext;

/// A workgroup of `fx_blur.wgsl`: `TILE` pixels along the pass on each of
/// `LINES` lines across it, as the kernel's constants of the same names.
pub(super) const TILE: u32 = 128;
pub(super) const LINES: u32 = 4;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct DirBlurParams {
    dx: f32,
    dy: f32,
    length: f32,
    taps: i32,
    edge: u32,
    mix_amt: f32,
    matte_on: f32,
    _pad0: f32,
}

impl FxEngine {
    pub fn dir_blur(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        matte: Option<&wgpu::Texture>,
        op: &DirBlurOp,
    ) -> wgpu::Texture {
        let out = overwrite_texture(ctx, w, h, "fx-dir-blur-out");
        let (pipeline, groups) = self.directional_pass(op, w, h);
        let params = DirBlurParams {
            dx: op.dx,
            dy: op.dy,
            length: op.length_px,
            taps: op.taps,
            edge: op.edge,
            mix_amt: op.mix,
            matte_on: f32::from(matte.is_some()),
            _pad0: 0.0,
        };
        self.dispatch_groups(
            ctx,
            pipeline,
            src,
            src,
            matte,
            &out,
            groups,
            bytemuck::bytes_of(&params),
        );
        out
    }

    fn directional_pass(
        &self,
        op: &DirBlurOp,
        w: u32,
        h: u32,
    ) -> (&super::EffectPipeline, [u32; 2]) {
        if op.taps >= 16 && (0.0..=766.0).contains(&op.length_px) {
            if op.dy == 0.0 && op.dx.abs() == 1.0 {
                return (&self.dir_line, [w.div_ceil(256), h]);
            }
            if op.dx == 0.0 && op.dy.abs() == 1.0 {
                return (&self.dir_line, [h.div_ceil(256), w]);
            }
        }
        (&self.dir_blur, [w.div_ceil(8), h.div_ceil(8)])
    }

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
        let params = bytemuck::bytes_of(p);
        self.dispatch_groups(ctx, &self.blur, src, orig, matte, dst, groups, params);
    }
}
