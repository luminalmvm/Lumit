use crate::GpuContext;

use super::{work_texture, FxEngine};

/// One resolved vignette (docs/08 §3.14): darkens toward black away from
/// the frame centre. Radius/Softness/Roundness are already-clamped
/// fractions; the kernel derives the distance metric from its own
/// `textureDimensions`, exactly like the CPU reference derives it from
/// `w`/`h` — no raster conversion happens host-side.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VignetteOp {
    /// 0..1: darkening strength; 0 is the neutral point.
    pub amount: f32,
    /// 0..1: the clear centre's reach.
    pub radius: f32,
    /// 0..1: feather width beyond radius.
    pub softness: f32,
    /// 0..1: 1 = circular, 0 = follows the frame's aspect.
    pub roundness: f32,
    /// Gamma on the falloff (T16): 1 = plain smoothstep.
    pub ramp: f32,
    pub power: bool,
    /// 0..1, blended against the unprocessed input.
    pub mix: f32,
    pub lens: Option<LensVignetteOp>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LensVignetteOp {
    pub natural: f32,
    pub falloff: f32,
    pub aspect: f32,
    pub clip: f32,
    pub reach: f32,
    pub plateau: f32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct VignetteParams {
    amount: f32,
    radius: f32,
    softness: f32,
    roundness: f32,
    ramp: f32,
    mix_amt: f32,
    model: u32,
    natural: f32,
    falloff: f32,
    aspect: f32,
    clip: f32,
    reach: f32,
    plateau: f32,
    power: f32,
    _pad: [f32; 2],
    frame: [f32; 4],
}

impl FxEngine {
    /// Apply one vignette (docs/08 §3.14) to a linear working texture,
    /// returning a new texture of the same size. One pointwise pass; the
    /// kernel derives the distance metric from its own texture size, and
    /// Amount 0 short-circuits inside it.
    pub fn vignette(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        op: &VignetteOp,
    ) -> wgpu::Texture {
        self.vignette_in(ctx, src, w, h, [0.0, 0.0, w as f32, h as f32], op)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn vignette_in(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        frame: [f32; 4],
        op: &VignetteOp,
    ) -> wgpu::Texture {
        let out = work_texture(ctx, w, h, "fx-vignette-out");
        let lens = op.lens.unwrap_or(LensVignetteOp {
            natural: 0.0,
            falloff: 0.0,
            aspect: 1.0,
            clip: 0.0,
            reach: 0.0,
            plateau: 0.0,
        });
        self.dispatch(
            ctx,
            &self.vignette,
            src,
            src,
            &out,
            w,
            h,
            bytemuck::bytes_of(&VignetteParams {
                amount: op.amount,
                radius: op.radius,
                softness: op.softness,
                roundness: op.roundness,
                ramp: op.ramp,
                mix_amt: op.mix,
                model: u32::from(op.lens.is_some()),
                natural: lens.natural,
                falloff: lens.falloff,
                aspect: lens.aspect,
                clip: lens.clip,
                reach: lens.reach,
                plateau: lens.plateau,
                power: f32::from(op.power),
                _pad: [0.0; 2],
                frame,
            }),
        );
        out
    }
}
