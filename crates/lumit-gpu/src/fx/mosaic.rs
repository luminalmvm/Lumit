use super::{work_texture, work_texture_as, FxEngine};
use crate::GpuContext;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MosaicOp {
    pub blocks: [i32; 2],
    pub sharp: bool,
    pub mix: f32,
    pub frame: Option<[i32; 4]>,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniform {
    blocks: [i32; 2],
    sharp: f32,
    mix_amt: f32,
    frame: [i32; 4],
    before: [i32; 2],
    _pad: [i32; 2],
}

impl FxEngine {
    pub fn mosaic(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        op: &MosaicOp,
    ) -> wgpu::Texture {
        let out = work_texture(ctx, w, h, "fx-mosaic-out");
        let blocks = op.blocks.map(|n| n.clamp(1, 2000));
        let size = [w as i32, h as i32];
        let frame = op.frame.unwrap_or([0, 0, size[0], size[1]]);
        let over = |room: i32, i: usize| {
            let len = frame[i + 2].max(1);
            (room.max(0) * blocks[i] + len - 1) / len
        };
        let before = [0, 1].map(|i| over(frame[i], i));
        let cells = [0, 1].map(|i| {
            let after = over(size[i] - frame[i] - frame[i + 2], i);
            (before[i] + blocks[i] + after).unsigned_abs()
        });
        let params = Uniform {
            blocks,
            sharp: f32::from(u8::from(op.sharp)),
            mix_amt: op.mix,
            frame,
            before,
            _pad: [0; 2],
        };
        let params = bytemuck::bytes_of(&params);
        if op.sharp {
            self.dispatch(ctx, &self.mosaic, src, src, &out, w, h, params);
            return out;
        }
        let [across, down] = cells;
        let fx = self.sampled(ctx);
        let rows = work_texture_as(ctx, across, h, fx.aside, "fx-mosaic-rows");
        fx.run(ctx, &fx.mosaic_rows, [src; 3], &rows, params);
        let cells = work_texture_as(ctx, across, down, fx.aside, "fx-mosaic-cells");
        fx.run(ctx, &fx.mosaic_cells, [&rows; 3], &cells, params);
        self.dispatch(ctx, &self.mosaic_lay, src, &cells, &out, w, h, params);
        ctx.recycle(rows);
        ctx.recycle(cells);
        out
    }
}
