use super::blur::{DirBlurOp, RadialBlurOp};
use super::gaussian::WIDEST_PX;
use super::{work_texture, work_texture_as, FxEngine};
use crate::GpuContext;

const LONG_STREAK: f32 = 48.0;
const WIDE_SWEEP: f32 = 96.0;
const MOST_TAPS: f32 = 1024.0;
const ZOOM: u32 = 0;
const SPIN: u32 = 1;
const MIRROR: u32 = 2;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct StreakParams {
    slope: [f32; 2],
    pad: [f32; 2],
    fine: [f32; 2],
    count: f32,
    start: f32,
    length: f32,
    edge: u32,
    mix_amt: f32,
    matte_on: f32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct RadialParams {
    centre: [f32; 2],
    pad: [f32; 2],
    turn: [f32; 2],
    span: f32,
    first: f32,
    count: f32,
    kind: u32,
    edge: u32,
    mix_amt: f32,
    fade: f32,
    power: f32,
    matte_on: f32,
    most: f32,
}

struct Sweep {
    size: [u32; 2],
    near: RadialParams,
    far: RadialParams,
}

fn sweep(w: u32, h: u32, k: f32, most: u32, op: &RadialBlurOp) -> Option<Sweep> {
    let (fw, fh) = (w as f32, h as f32);
    let [cx, cy] = op.centre_px;
    let far = cx.max(fw - cx).hypot(cy.max(fh - cy));
    let reach = k.min(1.0);
    let split = |turn: f32| (turn * far * 0.6).sqrt().ceil().max(1.0);
    let (count, span, first) = if op.kind == SPIN {
        let count = split(k);
        let span = k / count;
        (count, span, -0.5 * (count - 1.0) * span)
    } else {
        let (lo, hi) = match op.kind {
            ZOOM => (1.0 - 0.5 * k, 1.0 + 0.5 * k),
            _ => ((1.0 - reach).max(0.01), 1.0),
        };
        if lo <= 0.05 && op.kind == ZOOM {
            return None;
        }
        let turn = (hi / lo).ln();
        let count = split(turn);
        let span = turn / count;
        (count, span, lo.ln() + 0.5 * span)
    };
    let edge = (far * span * 0.55).ceil() + 3.0;
    let (pad, size) = if op.kind == SPIN {
        let turned = edge + (far * (0.5 * k).min(1.6)).ceil();
        let left = turned.min((far + 3.0 - cx).ceil());
        let top = turned.min((far + 3.0 - cy).ceil());
        let right = (fw + turned).min(cx + far + 3.0).ceil();
        let bottom = (fh + turned).min(cy + far + 3.0).ceil();
        ([left, top], [left + right, top + bottom])
    } else {
        ([edge, edge], [fw + 2.0 * edge, fh + 2.0 * edge])
    };
    let room = most as f32;
    if count.max(far * span) > MOST_TAPS {
        return None;
    }
    if size[0] > room || size[1] > room || size[0] * size[1] > 3.0 * fw * fh {
        return None;
    }
    let near = RadialParams {
        centre: op.centre_px,
        pad,
        turn: [span.cos(), span.sin()],
        span,
        first,
        count,
        kind: op.kind,
        edge: op.edge,
        mix_amt: 1.0,
        fade: 1.0 - reach,
        power: 3.0 * (1.0 - reach / 3.0) / reach,
        matte_on: 0.0,
        most: MOST_TAPS,
    };
    Some(Sweep {
        size: [size[0].max(1.0) as u32, size[1].max(1.0) as u32],
        near,
        far: RadialParams {
            mix_amt: op.mix,
            ..near
        },
    })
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
        let fx = self.sampled(ctx);
        let out = work_texture(ctx, w, h, "fx-dir-blur-out");
        let (ax, ay) = (op.dx.abs(), op.dy.abs());
        let major = ax.max(ay).max(1e-6);
        let length_px = op.length_px.min(WIDEST_PX);
        let steps = (length_px * major).max(1.0);
        let near = steps.sqrt().round().clamp(1.0, 64.0);
        let far = (steps / near).ceil();
        let run = steps / far;
        let pad = (0.5 * run).ceil() + 2.0;
        let slanted = ax.min(ay) > 1e-6 * major;
        let fine = match (slanted, ax >= ay) {
            (false, _) => [1.0, 1.0],
            (true, true) => [1.0, 2.0],
            (true, false) => [2.0, 1.0],
        };
        let wide = [
            (w + 2 * pad as u32) * fine[0] as u32,
            (h + 2 * pad as u32) * fine[1] as u32,
        ];
        let room = ctx.device.limits().max_texture_dimension_2d;
        let whole = matte.is_none() && op.edge != MIRROR && wide[0].max(wide[1]) <= room;
        if length_px > LONG_STREAK && whole {
            let slope = |by: f32| [op.dx / major * by, op.dy / major * by];
            let first = StreakParams {
                slope: slope(run / near),
                pad: [pad, pad],
                fine,
                count: near,
                start: -0.5 * (near - 1.0),
                length: length_px,
                edge: op.edge,
                mix_amt: 1.0,
                matte_on: 0.0,
            };
            let second = StreakParams {
                slope: slope(run),
                count: far,
                start: -0.5 * (far - 1.0),
                mix_amt: op.mix,
                ..first
            };
            let [cw, ch] = wide;
            let tmp = work_texture_as(ctx, cw, ch, fx.aside, "fx-dir-blur-near");
            let bytes = bytemuck::bytes_of(&first);
            fx.run(ctx, &fx.streak_near, [src, src, src], &tmp, bytes);
            let bytes = bytemuck::bytes_of(&second);
            fx.run(ctx, &fx.streak_far, [&tmp, src, &tmp], &out, bytes);
            ctx.recycle(tmp);
            return out;
        }
        let p = StreakParams {
            slope: [op.dx, op.dy],
            pad: [0.0; 2],
            fine: [1.0; 2],
            count: MOST_TAPS,
            start: 0.0,
            length: length_px,
            edge: op.edge,
            mix_amt: op.mix,
            matte_on: f32::from(matte.is_some()),
        };
        let from = [src, src, matte.unwrap_or(src)];
        fx.run(ctx, &fx.streak, from, &out, bytemuck::bytes_of(&p));
        out
    }

    pub fn radial_blur(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        matte: Option<&wgpu::Texture>,
        op: &RadialBlurOp,
    ) -> wgpu::Texture {
        let fx = self.sampled(ctx);
        let out = work_texture(ctx, w, h, "fx-radial-blur-out");
        let half = 0.5 * (w as f32).hypot(h as f32);
        let amount_px = op.amount_px.min(WIDEST_PX);
        let k = amount_px / half.max(1e-6);
        let room = ctx.device.limits().max_texture_dimension_2d;
        let parts = (matte.is_none() && op.edge != MIRROR && amount_px > WIDE_SWEEP)
            .then(|| sweep(w, h, k, room, op))
            .flatten();
        if let Some(Sweep { size, near, far }) = parts {
            let tmp = work_texture_as(ctx, size[0], size[1], fx.aside, "fx-radial-blur-near");
            let bytes = bytemuck::bytes_of(&near);
            fx.run(ctx, &fx.radial_near, [src, src, src], &tmp, bytes);
            let bytes = bytemuck::bytes_of(&far);
            fx.run(ctx, &fx.radial_far, [&tmp, src, &tmp], &out, bytes);
            ctx.recycle(tmp);
            return out;
        }
        let p = RadialParams {
            centre: op.centre_px,
            pad: [0.0; 2],
            turn: [0.0; 2],
            span: k,
            first: 0.0,
            count: 0.0,
            kind: op.kind,
            edge: op.edge,
            mix_amt: op.mix,
            fade: 0.0,
            power: 0.0,
            matte_on: f32::from(matte.is_some()),
            most: MOST_TAPS,
        };
        let from = [src, src, matte.unwrap_or(src)];
        fx.run(ctx, &fx.radial, from, &out, bytemuck::bytes_of(&p));
        out
    }
}
