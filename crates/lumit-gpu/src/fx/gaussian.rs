//! One pass of the shared gaussian (`fx_blur.wgsl`), dispatched in tiles of
//! rows or columns rather than the usual 8×8 squares.

use super::{blur::BlurParams, work_texture, work_texture_as, FxEngine};
use crate::GpuContext;

/// A workgroup of `fx_blur.wgsl`: `TILE` pixels along the pass on each of
/// `LINES` lines across it, as the kernel's constants of the same names.
pub(super) const TILE: u32 = 128;
pub(super) const LINES: u32 = 4;
const MARGIN: u32 = 3;
const FIRST: u32 = 2;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct WideParams {
    dir: [f32; 2],
    sigma: f32,
    reach: f32,
    step: f32,
    edge: u32,
    mix_amt: f32,
    lead: f32,
    channels: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct VaryParams {
    dir: [f32; 2],
    mix_amt: f32,
    edge: u32,
    levels: i32,
    _pad: [f32; 3],
    radii: [f32; 4],
}

pub(super) struct Gauss<'a> {
    pub(super) orig: &'a wgpu::Texture,
    pub(super) radius_px: f32,
    pub(super) edge: u32,
    pub(super) mix: f32,
    pub(super) channels: [f32; 4],
}

pub(super) const WIDEST_PX: f32 = 100_000.0;

pub(super) fn spread(radius_px: f32) -> (f32, f32) {
    let r = radius_px.clamp(1e-2, WIDEST_PX);
    let sigma = (0.5 * r * (1.0 - 0.2263 * (-(1.62 + 0.5 / r) / r).exp()).sqrt()).max(1e-3);
    let reach = if radius_px < 1e-2 {
        0.0
    } else {
        (3.0 * sigma).floor().max(1.0)
    };
    (sigma, reach)
}

impl FxEngine {
    pub(super) fn gauss(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        op: &Gauss<'_>,
    ) -> wgpu::Texture {
        let out = work_texture(ctx, w, h, "fx-blur-out");
        let (sigma, reach) = spread(op.radius_px);
        if reach < 1.0 {
            let p = BlurParams {
                dir: [1.0, 0.0],
                radius: 0.0,
                sigma,
                edge: op.edge,
                mix_amt: 0.0,
                matte_on: 0.0,
                from_x: 0.0,
                field: [[0.0; 4]; 3],
            };
            self.gaussian_pass(ctx, src, op.orig, None, &out, w, h, &p);
            return out;
        }
        let thin = if op.edge < 2 && sigma >= 32.0 {
            (sigma / 16.0).floor()
        } else {
            1.0
        };
        let step = match sigma {
            s if s < 4.0 => 1.0,
            s if s < 12.0 => 2.0,
            _ if thin > 1.0 => 4.0 * thin,
            s => (s * 0.25).floor(),
        };
        let fx = self.sampled(ctx);
        let params = |dir: [f32; 2], lead: f32| WideParams {
            dir,
            sigma,
            reach,
            step,
            edge: op.edge,
            mix_amt: op.mix,
            lead,
            channels: op.channels,
        };
        let run = |kernel, from: &wgpu::Texture, to: &wgpu::Texture, p: WideParams| {
            fx.run(
                ctx,
                kernel,
                [from, op.orig, from],
                to,
                bytemuck::bytes_of(&p),
            );
        };
        if step <= 1.0 {
            self.gauss_fine(ctx, src, &out, op, sigma, reach);
            return out;
        }
        let nodes = |n: u32| (n.saturating_sub(1) as f32 / step).ceil() as u32 + 3;
        let (cw, ch) = (nodes(w), nodes(h));
        let across = work_texture_as(ctx, cw, h, fx.aside, "fx-blur-across");
        let coarse = work_texture_as(ctx, cw, ch, fx.aside, "fx-blur-coarse");
        if thin > 1.0 {
            let near = 0.75 * thin;
            let far = (sigma * sigma - near * near).sqrt() / thin;
            let tw = (w.saturating_sub(1) as f32 / thin).ceil() as u32 + 9;
            let narrow = work_texture_as(ctx, tw, h, fx.aside, "fx-blur-narrow");
            let first = WideParams {
                sigma: near,
                reach: (3.0 * near).floor(),
                step: thin,
                ..params([1.0, 0.0], 4.0)
            };
            run(&fx.blur_down, src, &narrow, first);
            let second = WideParams {
                sigma: far,
                reach: (3.0 * far).floor(),
                step: 4.0,
                edge: 1,
                ..params([1.0, 0.0], 0.0)
            };
            run(&fx.blur_down, &narrow, &across, second);
            ctx.recycle(narrow);
        } else {
            run(&fx.blur_down, src, &across, params([1.0, 0.0], 1.0));
        }
        run(&fx.blur_down, &across, &coarse, params([0.0, 1.0], 1.0));
        run(&fx.blur_up, &coarse, &out, params([0.0, 0.0], 1.0));
        ctx.recycle(across);
        ctx.recycle(coarse);
        out
    }

    pub(super) fn gauss_exact(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        radius_px: f32,
    ) -> wgpu::Texture {
        let (sigma, reach) = spread(radius_px);
        let tmp = work_texture(ctx, w, h, "fx-blur-tmp");
        let out = work_texture(ctx, w, h, "fx-blur-out");
        for (dir, from, to) in [([1.0, 0.0], src, &tmp), ([0.0, 1.0], &tmp, &out)] {
            let p = BlurParams {
                dir,
                radius: reach,
                sigma,
                edge: 1,
                mix_amt: 1.0,
                matte_on: 0.0,
                from_x: 0.0,
                field: [[0.0; 4]; 3],
            };
            self.gaussian_pass(ctx, from, src, None, to, w, h, &p);
        }
        ctx.recycle(tmp);
        out
    }

    pub(super) fn gauss_fine(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        out: &wgpu::Texture,
        op: &Gauss<'_>,
        sigma: f32,
        reach: f32,
    ) {
        let fx = self.sampled(ctx);
        let tmp = work_texture_as(ctx, out.width(), out.height(), fx.aside, "fx-blur-tmp");
        let run = |kernel, from, to: &wgpu::Texture, dir: [f32; 2]| {
            let p = WideParams {
                dir,
                sigma,
                reach,
                step: 1.0,
                edge: op.edge,
                mix_amt: op.mix,
                lead: 0.0,
                channels: op.channels,
            };
            let reads = [from, op.orig, from];
            fx.run(ctx, kernel, reads, to, bytemuck::bytes_of(&p));
        };
        run(&fx.blur_down, src, &tmp, [1.0, 0.0]);
        run(&fx.blur_across, &tmp, out, [0.0, 1.0]);
        ctx.recycle(tmp);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn gauss_varied(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        matte: &wgpu::Texture,
        radii: [f32; 4],
        edge: u32,
        mix: f32,
    ) -> Option<wgpu::Texture> {
        let sigma = spread(radii.into_iter().fold(0.0, f32::max)).0;
        let levels = if sigma < 12.0 {
            0
        } else {
            (sigma * 0.5).log2() as u32
        };
        let room = |n: u32, level: u32| n.div_ceil(1 << level) + 2 * MARGIN;
        let packed = |n: u32| {
            (FIRST..=levels)
                .map(|level| room(n, level))
                .sum::<u32>()
                .max(1)
        };
        let (pw, ph) = (packed(w), packed(h));
        let widest = ctx.device.limits().max_texture_dimension_2d;
        if edge > 1 || levels > 16 || pw.max(ph) > widest {
            return None;
        }
        let fx = self.sampled(ctx);
        let params = |dir: [f32; 2]| VaryParams {
            dir,
            mix_amt: mix,
            edge,
            levels: levels as i32,
            _pad: [0.0; 3],
            radii,
        };
        let shrunk = |from: &wgpu::Texture, dir: [f32; 2]| {
            let wide = dir[0] > 0.5;
            let n = if wide { w } else { h };
            let level = |from: &wgpu::Texture, along: u32, levels: u32, base: u32| {
                let size = if wide { [along, h] } else { [w, along] };
                let to = work_texture_as(ctx, size[0], size[1], fx.aside, "fx-blur-small");
                let p = VaryParams {
                    edge: if base == 0 { edge } else { 1 },
                    levels: levels as i32,
                    radii: [n as f32, base as f32, 0.0, 0.0],
                    ..params(dir)
                };
                if levels > 0 {
                    let bytes = bytemuck::bytes_of(&p);
                    fx.run(ctx, &fx.vary_shrink, [from, from, from], &to, bytes);
                }
                to
            };
            let along = if wide { pw } else { ph };
            if levels <= FIRST {
                return level(from, along, levels, 0);
            }
            let fine = level(from, room(n, FIRST), FIRST, 0);
            let all = level(&fine, along, levels, FIRST);
            ctx.recycle(fine);
            all
        };
        let across = params([1.0, 0.0]);
        let small = shrunk(src, across.dir);
        let tmp = work_texture_as(ctx, w, h, fx.aside, "fx-blur-tmp");
        let bytes = bytemuck::bytes_of(&across);
        let from = [src, src, matte, &small];
        fx.run_with(ctx, &fx.vary_across, from, &tmp, bytes);
        ctx.recycle(small);
        let down = params([0.0, 1.0]);
        let small = shrunk(&tmp, down.dir);
        let out = work_texture(ctx, w, h, "fx-blur-out");
        let bytes = bytemuck::bytes_of(&down);
        let from = [&tmp, src, matte, &small];
        fx.run_with(ctx, &fx.vary_down, from, &out, bytes);
        ctx.recycle(small);
        ctx.recycle(tmp);
        Some(out)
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
        ctx.fills(dst, w, h, &[src, orig]);
        self.dispatch_groups(ctx, &self.blur, src, orig, matte, dst, groups, params);
    }
    pub(super) fn gaussian_part(
        &self,
        ctx: &GpuContext,
        [src, orig]: [&wgpu::Texture; 2],
        dst: &wgpu::Texture,
        [x0, y0, x1, y1]: [u32; 4],
        mut p: BlurParams,
    ) {
        (p.from_x, p.field[2][3]) = (x0 as f32, y0 as f32);
        if [x0, y0] == [0, 0] {
            ctx.fills(dst, x1, y1, &[src, orig]);
        }
        let groups = if p.dir[0] > 0.5 {
            [(x1 - x0).div_ceil(TILE), (y1 - y0).div_ceil(LINES)]
        } else {
            [(x1 - x0).div_ceil(LINES), (y1 - y0).div_ceil(TILE)]
        };
        let params = bytemuck::bytes_of(&p);
        self.dispatch_groups(ctx, &self.blur, src, orig, None, dst, groups, params);
    }
}
