use super::{work_texture, FxEngine};
use crate::GpuContext;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StripCell {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
    pub end: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct StripParams {
    origin: [i32; 2],
    size: [i32; 2],
    start: [f32; 2],
    cell: [f32; 2],
    end: f32,
    _pad: [f32; 3],
}

impl StripCell {
    fn laid(&self, (w, h): (u32, u32)) -> Option<StripParams> {
        let (left, top) = (self.left.round(), self.top.round());
        let right = (self.left + self.width).round().min(self.end.ceil());
        let bottom = top + self.height.round().max(1.0);
        let within = |v: f32, most: u32| v.clamp(0.0, most as f32) as i32;
        let origin = [within(left, w), within(top, h)];
        let size = [within(right, w) - origin[0], within(bottom, h) - origin[1]];
        (size[0] > 0 && size[1] > 0).then_some(StripParams {
            origin,
            size,
            start: [self.left, top],
            cell: [self.width, bottom - top],
            end: self.end,
            _pad: [0.0; 3],
        })
    }
}

impl FxEngine {
    pub fn film_strip(
        &self,
        ctx: &GpuContext,
        raster: (u32, u32),
        cells: impl Iterator<Item = (StripCell, wgpu::Texture)>,
    ) -> wgpu::Texture {
        let out = work_texture(ctx, raster.0, raster.1, "fx-film-strip-out");
        for (cell, picture) in cells {
            let Some(params) = cell.laid(raster) else {
                continue;
            };
            let groups = params.size.map(|side| (side as u32).div_ceil(8));
            let bytes = bytemuck::bytes_of(&params);
            let (pass, src) = (&self.film_strip, &picture);
            self.dispatch_groups(ctx, pass, src, src, None, &out, groups, bytes);
        }
        out
    }
}
