use super::{work_texture, FxEngine};
use crate::GpuContext;

const BLOCK: u32 = 16;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniform {
    stage: u32,
    _pad: [u32; 3],
}

impl FxEngine {
    pub(super) fn alpha_box(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
    ) -> wgpu::Texture {
        let mut cells = [w, h];
        let mut found: Option<wgpu::Texture> = None;
        loop {
            cells = cells.map(|n| n.div_ceil(BLOCK).max(1));
            let [across, down] = [cells[0] * 2, cells[1]];
            let out = work_texture(ctx, across, down, "fx-alpha-box");
            let uniform = Uniform {
                stage: u32::from(found.is_some()),
                _pad: [0; 3],
            };
            let from = found.as_ref().unwrap_or(src);
            let params = bytemuck::bytes_of(&uniform);
            self.dispatch(ctx, &self.alpha_box, from, from, &out, across, down, params);
            if let Some(spent) = found.replace(out.clone()) {
                ctx.recycle(spent);
            }
            if cells == [1, 1] {
                return out;
            }
        }
    }
}
