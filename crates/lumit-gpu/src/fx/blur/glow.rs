use super::{
    BlurParams, GlowExpParams, GlowFringe, GlowGaussianOp, GlowOctaveOp, GlowOp, GlowParams,
    GlowShape,
};
use crate::fx::gaussian::Gauss;
use crate::fx::{work_texture, work_texture_as, FxEngine};
use crate::GpuContext;

const SAMPLED_REACH: f32 = 14.0;
const GLOW_LEAP: f32 = 3.99;

fn margin(step: f32, start: [f32; 2]) -> [f32; 2] {
    if step > 1.0 {
        start.map(|n| 2.0 + n)
    } else {
        [0.0; 2]
    }
}

impl FxEngine {
    /// Apply one glow (docs/08 §3.3, v1 core) to a linear working texture,
    /// returning a new texture of the same size. The bright pass keeps only
    /// the light above the threshold (soft knee, all four premultiplied
    /// channels, as the halo carries alpha), the shared separable gaussian
    /// widens it on a coarser grid, read far enough out to leave no edge
    /// (Repeat edges, fixed: the halo holds its strength along frame
    /// borders), and the combine pass adds
    /// `intensity · tint · halo` back onto the untouched input in linear,
    /// alpha saturating at 1. Halo only leaves the input out of the sum
    /// before Mix is applied.
    ///
    /// **Falloff** above 0 skips the gaussian and builds the halo from round
    /// exponentials instead, see `fx_glow_exp.wgsl`.
    ///
    /// **Chromatic aberration** is the ordinary directional fringe run on the
    /// finished halo, before the recombine, so the bloom breaks into colour and
    /// the picture under it does not. Either tier of it, since it is RGB
    /// split's own two kernels being called. No fringe runs nothing.
    pub fn glow(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        matte: Option<&wgpu::Texture>,
        op: &GlowOp,
    ) -> wgpu::Texture {
        let bright = work_texture(ctx, w, h, "fx-glow-bright");
        let params = GlowParams {
            tint: op.tint,
            threshold: op.threshold,
            knee: op.knee,
            intensity: op.intensity,
            mix_amt: op.mix,
            // The Matte gates the SEED — see fx_glow.wgsl. It touches
            // the bright pass only: the halo then spreads from the pixels that
            // survived, which is the whole difference from dissolving the
            // finished glow.
            matte_on: f32::from(matte.is_some()),
            rolloff: op.rolloff,
            halo_only: f32::from(op.halo_only),
            whole_colour: f32::from(op.whole_colour),
            edge_gain: op.edge.map_or(0.0, |e| e.1),
            edge_step: op.edge.map_or(0, |e| e.0),
            _pad: [0; 2],
        };
        // The bright pass wants ONE picture, so its `orig` slot is free and the
        // matte rides in it (the kernel's own comment says so). Passing it as
        // the matte binding instead would work equally well; this keeps the
        // shared blur kernel below the only user of binding 4.
        self.dispatch(
            ctx,
            &self.glow_bright,
            src,
            matte.unwrap_or(src),
            &bright,
            w,
            h,
            bytemuck::bytes_of(&params),
        );
        let halo = match &op.shape {
            GlowShape::Gaussian(g) => self.glow_gaussian(ctx, &bright, w, h, g),
            GlowShape::Exponential(octaves) => self.glow_exponential(ctx, &bright, w, h, octaves),
        };
        let halo = if let Some(fringe) = &op.fringe {
            let split = match fringe {
                GlowFringe::Classic(f) => self.rgb_split(ctx, &halo, w, h, None, f),
                GlowFringe::Spectral(f) => self.spectral_split(ctx, &halo, w, h, None, f),
            };
            ctx.recycle(halo);
            split
        } else {
            halo
        };
        let out = bright;
        self.dispatch(
            ctx,
            &self.glow_combine,
            &halo,
            src,
            &out,
            w,
            h,
            bytemuck::bytes_of(&params),
        );
        ctx.recycle(halo);
        out
    }

    /// The halo at Falloff 0: shrunk onto a grid, blurred there by the shared
    /// gaussian read 6σ out, and scaled back up. The CPU reference is
    /// `cpu::glow::glow_gaussian`.
    pub(in crate::fx) fn glow_gaussian(
        &self,
        ctx: &GpuContext,
        bright: &wgpu::Texture,
        w: u32,
        h: u32,
        g: &GlowGaussianOp,
    ) -> wgpu::Texture {
        let blur = |src: &wgpu::Texture, w: u32, h: u32| {
            let out = work_texture(ctx, w, h, "fx-glow-lit");
            if g.reach > SAMPLED_REACH {
                let tmp = work_texture(ctx, w, h, "fx-glow-tmp");
                let pass = |from: &wgpu::Texture, to: &wgpu::Texture, dir: [f32; 2]| {
                    let p = BlurParams {
                        dir,
                        radius: g.reach,
                        sigma: g.sigma,
                        edge: 1,
                        mix_amt: 1.0,
                        matte_on: 0.0,
                        from_x: 0.0,
                        field: [[0.0; 4]; 3],
                    };
                    self.gaussian_pass(ctx, from, from, None, to, w, h, &p);
                };
                pass(src, &tmp, [1.0, 0.0]);
                pass(&tmp, &out, [0.0, 1.0]);
                ctx.recycle(tmp);
                return out;
            }
            let op = Gauss {
                orig: src,
                radius_px: 0.0,
                edge: 1,
                mix: 1.0,
                channels: [1.0; 4],
            };
            self.gauss_fine(ctx, src, &out, &op, g.sigma, g.reach.ceil());
            out
        };
        // A grid as fine as the picture is the picture: the tent and the
        // scale-up would copy it there and back, texel for texel.
        if g.step <= 1.0 {
            return blur(bright, w, h);
        }
        let room = margin(g.step, g.start);
        let coarse = self.glow_shrunk(ctx, bright, g.step, g.grid, [[0.0; 2], room]);
        let [cw, ch] = g.grid;
        let lit = blur(&coarse, cw, ch);
        let halo = self.glow_grown(ctx, &lit, [w, h], g.step, room, true);
        ctx.recycle(coarse);
        ctx.recycle(lit);
        halo
    }

    pub(super) fn glow_shrunk(
        &self,
        ctx: &GpuContext,
        from: &wgpu::Texture,
        step: f32,
        [cw, ch]: [u32; 2],
        [came_from, goes_to]: [[f32; 2]; 2],
    ) -> wgpu::Texture {
        let fx = self.sampled(ctx);
        let across = work_texture_as(ctx, cw, from.height(), fx.aside, "fx-glow-across");
        let coarse = work_texture_as(ctx, cw, ch, fx.aside, "fx-glow-coarse");
        for (src, dst, axis) in [(from, &across, 0), (&across, &coarse, 1)] {
            let p = GlowExpParams {
                step,
                axis,
                came_from,
                goes_to,
                ..Default::default()
            };
            fx.run(ctx, &fx.glow_down, [src; 3], dst, bytemuck::bytes_of(&p));
        }
        ctx.recycle(across);
        coarse
    }

    pub(super) fn glow_grown(
        &self,
        ctx: &GpuContext,
        lit: &wgpu::Texture,
        [w, h]: [u32; 2],
        step: f32,
        came_from: [f32; 2],
        soft: bool,
    ) -> wgpu::Texture {
        let fx = self.sampled(ctx);
        let halo = work_texture(ctx, w, h, "fx-glow-halo");
        let p = GlowExpParams {
            step,
            first: 1,
            soft: u32::from(soft),
            came_from,
            ..Default::default()
        };
        fx.run(ctx, &fx.glow_up, [lit; 3], &halo, bytemuck::bytes_of(&p));
        halo
    }

    /// The halo for a Falloff above 0: each exponential is shrunk onto its
    /// own grid, convolved there, and added to the next finer one. The CPU
    /// reference is `cpu::glow::glow_exponential`.
    pub(in crate::fx) fn glow_exponential(
        &self,
        ctx: &GpuContext,
        bright: &wgpu::Texture,
        w: u32,
        h: u32,
        octaves: &[GlowOctaveOp],
    ) -> wgpu::Texture {
        let fx = self.sampled(ctx);
        let room = |[cw, ch]: [u32; 2]| work_texture_as(ctx, cw, ch, fx.aside, "fx-glow-lit");
        let mut grids: Vec<(f32, [f32; 2], wgpu::Texture)> = Vec::new();
        let mut lit: Vec<wgpu::Texture> = Vec::new();
        for o in octaves {
            if o.step > 1.0 {
                let near =
                    |(step, ..): &&(f32, [f32; 2], wgpu::Texture)| o.step >= step * GLOW_LEAP;
                let from = grids.iter().rev().find(near);
                let (step, room, from) = from
                    .map_or((1.0, [0.0; 2], bright), |(step, room, from)| {
                        (*step, *room, from)
                    });
                let margins = [room, margin(o.step, o.start)];
                let coarse = self.glow_shrunk(ctx, from, o.step / step, o.grid, margins);
                grids.push((o.step, margins[1], coarse));
            }
            let coarse = match grids.last() {
                Some((.., coarse)) if o.step > 1.0 => coarse,
                _ => bright,
            };
            let out = room(o.grid);
            if o.taps > super::round::WORTH_IT {
                self.glow_round(ctx, coarse, &out, o);
                lit.push(out);
                continue;
            }
            let p = GlowExpParams {
                lambda: o.lambda,
                weight: o.weight,
                taps: o.taps,
                reach: o.reach,
                ..Default::default()
            };
            fx.run(
                ctx,
                &fx.glow_conv,
                [coarse; 3],
                &out,
                bytemuck::bytes_of(&p),
            );
            lit.push(out);
        }
        // Nothing recorded after this reads them, so a later pass can.
        for (.., spent) in grids {
            ctx.recycle(spent);
        }
        let mut sum: Option<(f32, [f32; 2], wgpu::Texture)> = None;
        for (o, lit) in octaves.iter().zip(lit).rev() {
            let here = margin(o.step, o.start);
            let halo = match sum.take() {
                None => lit,
                Some((step, came_from, wide)) => {
                    let out = room(o.grid);
                    let p = GlowExpParams {
                        step: step / o.step,
                        came_from,
                        goes_to: here,
                        ..Default::default()
                    };
                    let from = [&wide, &lit, &wide];
                    fx.run(ctx, &fx.glow_lift, from, &out, bytemuck::bytes_of(&p));
                    ctx.recycle(wide);
                    ctx.recycle(lit);
                    out
                }
            };
            sum = Some((o.step, here, halo));
        }
        let Some((step, came_from, halo)) = sum else {
            return work_texture(ctx, w, h, "fx-glow-halo");
        };
        let out = self.glow_grown(ctx, &halo, [w, h], step, came_from, false);
        ctx.recycle(halo);
        out
    }
}
