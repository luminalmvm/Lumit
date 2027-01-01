use super::{BlurOp, DropShadowOp, DropShadowParams};
use crate::fx::{work_texture, FxEngine};
use crate::GpuContext;

impl FxEngine {
    pub fn style_shadow(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        shape: Option<&wgpu::Texture>,
        w: u32,
        h: u32,
        op: &DropShadowOp,
    ) -> wgpu::Texture {
        self.cast_shadow(ctx, src, shape, w, h, None, op)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn cast_shadow(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        shape: Option<&wgpu::Texture>,
        w: u32,
        h: u32,
        matte: Option<&wgpu::Texture>,
        op: &DropShadowOp,
    ) -> wgpu::Texture {
        let soft = self.blur(
            ctx,
            shape.unwrap_or(src),
            w,
            h,
            None,
            &BlurOp {
                radius_px: op.softness_px,
                edge: 0,
                mix: 1.0,
            },
        );
        let out = work_texture(ctx, w, h, "fx-drop-shadow-out");
        self.dispatch_matted(
            ctx,
            &self.drop_shadow,
            src,
            &soft,
            shape.or(matte),
            &out,
            w,
            h,
            bytemuck::bytes_of(&DropShadowParams {
                colour: [op.colour[0], op.colour[1], op.colour[2], 1.0],
                offset: op.offset,
                opacity: op.opacity,
                mix_amt: op.mix,
                shadow_only: u32::from(op.shadow_only),
                matte_on: f32::from(matte.is_some()),
                spread_scale: op.spread_scale,
                knockout: u32::from(op.knockout),
                invert: u32::from(op.invert),
                inner: u32::from(op.inner),
                shaped: u32::from(shape.is_some()),
                twin: u32::from(op.twin),
            }),
        );
        ctx.recycle(soft);
        out
    }
}
