use super::{overwrite_texture, FxEngine};
use crate::GpuContext;

impl FxEngine {
    pub fn clone_deformer(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        other: Option<&wgpu::Texture>,
        spans: Option<Vec<[f32; 4]>>,
        operation: u32,
        mix: f32,
    ) -> wgpu::Texture {
        let (w, h) = (src.width(), src.height());
        let mask = spans.map(|mut table| {
            let width = 1024;
            let height = table.len().div_ceil(width);

            table.resize(width * height, [0.0; 4]);
            super::common::upload_table(
                ctx,
                bytemuck::cast_slice(&table),
                width as u32,
                height as u32,
                "fx-clone-spans",
            )
        });
        let params = [
            operation,
            u32::from(other.is_some()),
            u32::from(mask.is_some()),
            (mix / 100.0).clamp(0.0, 1.0).to_bits(),
        ];
        let out = overwrite_texture(ctx, w, h, "fx-clone-deformer");
        self.dispatch_matted(
            ctx,
            &self.clone_deformer,
            src,
            other.unwrap_or(src),
            mask.as_ref(),
            &out,
            w,
            h,
            bytemuck::bytes_of(&params),
        );
        out
    }
}
