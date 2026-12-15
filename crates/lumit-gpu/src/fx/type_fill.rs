use super::{common, overwrite_texture, FxEngine};
use crate::GpuContext;

#[derive(Clone, Copy)]
pub struct Region {
    pub threshold: f32,
    pub invert: bool,
    pub luminance: bool,
    pub vertical: bool,
    pub fit: bool,
    pub clip: bool,
}

impl Region {
    fn params(self, stride: u32) -> [u32; 8] {
        [
            self.threshold.to_bits(),
            self.invert.into(),
            self.luminance.into(),
            self.vertical.into(),
            self.fit.into(),
            self.clip.into(),
            stride,
            0,
        ]
    }
}

impl FxEngine {
    pub fn word_spans(
        &self,
        ctx: &GpuContext,
        source: &wgpu::Texture,
        region: Region,
        bands: &[[f32; 2]],
    ) -> Option<Vec<f32>> {
        let (w, h) = if region.vertical {
            (source.height(), source.width())
        } else {
            (source.width(), source.height())
        };
        let count = u32::try_from(bands.len()).ok()?;
        if count == 0 || count > ctx.device.limits().max_texture_dimension_2d || h > u16::MAX as u32
        {
            return None;
        }
        let rows: Vec<_> = bands
            .iter()
            .map(|&[a, b]| {
                let mid = ((a + b) * 0.5).clamp(0.0, h as f32 - 1.0);
                let stop = if b - a < 1.0 {
                    0.0
                } else {
                    b.ceil().min(h as f32)
                };
                [a.max(0.0), stop, mid, 0.0]
            })
            .collect();
        let table =
            common::upload_table(ctx, bytemuck::cast_slice(&rows), count, 1, "fx-word-bands");
        let out = overwrite_texture(ctx, w, count, "fx-word-spans");
        self.dispatch(
            ctx,
            &self.word_spans,
            source,
            &table,
            &out,
            w,
            count,
            bytemuck::bytes_of(&region.params(0)),
        );
        let spans = common::readback_linear_f32(ctx, &out, w, count).ok();
        ctx.recycle(out);
        spans
    }

    pub fn draw_words(
        &self,
        ctx: &GpuContext,
        source: &wgpu::Texture,
        region: Region,
        mut records: Vec<[f32; 4]>,
    ) -> Option<wgpu::Texture> {
        let max_side = ctx.device.limits().max_texture_dimension_2d;
        let stride = max_side.min(2048);
        let rows = u32::try_from(records.len()).ok()?.div_ceil(stride);
        if rows == 0 || rows > max_side {
            return None;
        }
        records.resize((stride * rows) as usize, [0.0; 4]);
        let table = common::upload_table(
            ctx,
            bytemuck::cast_slice(&records),
            stride,
            rows,
            "fx-word-sheet",
        );
        let (w, h) = (source.width(), source.height());
        let out = overwrite_texture(ctx, w, h, "fx-draw-words");
        self.dispatch(
            ctx,
            &self.draw_words,
            source,
            &table,
            &out,
            w,
            h,
            bytemuck::bytes_of(&region.params(stride)),
        );
        Some(out)
    }
}
