use super::{
    BlurParams, GlowExpParams, GlowFringe, GlowGaussianOp, GlowOctaveOp, GlowOp, GlowParams,
    GlowShape,
};
use crate::fx::{work_texture, FxEngine};
use crate::GpuContext;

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
            _pad: 0.0,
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
    /// `cpu::glow_gaussian`.
    pub(in crate::fx) fn glow_gaussian(
        &self,
        ctx: &GpuContext,
        bright: &wgpu::Texture,
        w: u32,
        h: u32,
        g: &GlowGaussianOp,
    ) -> wgpu::Texture {
        let [cw, ch] = g.grid;
        let blur = |dir: [f32; 2]| BlurParams {
            dir,
            radius: g.reach,
            sigma: g.sigma,
            edge: 1,
            mix_amt: 1.0,
            matte_on: 0.0,
            _pad0: 0.0,
            field: [[0.0; 4]; 3],
        };
        // A grid as fine as the picture is the picture: the tent and the
        // scale-up would copy it there and back, texel for texel.
        if g.step <= 1.0 {
            let tmp = work_texture(ctx, w, h, "fx-glow-tmp");
            let halo = work_texture(ctx, w, h, "fx-glow-halo");
            self.gaussian_pass(ctx, bright, bright, None, &tmp, w, h, &blur([1.0, 0.0]));
            self.gaussian_pass(ctx, &tmp, &tmp, None, &halo, w, h, &blur([0.0, 1.0]));
            ctx.recycle(tmp);
            return halo;
        }
        let grid = |axis: u32| GlowExpParams {
            step: g.step,
            lambda: 0.0,
            weight: 1.0,
            axis,
            first: 1,
            taps: 0,
            reach: 0.0,
            _pad: 0.0,
        };
        let (across, across_p) = (work_texture(ctx, cw, h, "fx-glow-across"), grid(0));
        let (coarse, coarse_p) = (work_texture(ctx, cw, ch, "fx-glow-coarse"), grid(1));
        let (tmp, tmp_p) = (work_texture(ctx, cw, ch, "fx-glow-tmp"), blur([1.0, 0.0]));
        let (lit, lit_p) = (work_texture(ctx, cw, ch, "fx-glow-lit"), blur([0.0, 1.0]));
        let halo = work_texture(ctx, w, h, "fx-glow-halo");
        let down = &self.glow_exp_down;
        self.dispatch(
            ctx,
            down,
            bright,
            bright,
            &across,
            cw,
            h,
            bytemuck::bytes_of(&across_p),
        );
        self.dispatch(
            ctx,
            down,
            &across,
            &across,
            &coarse,
            cw,
            ch,
            bytemuck::bytes_of(&coarse_p),
        );
        self.gaussian_pass(ctx, &coarse, &coarse, None, &tmp, cw, ch, &tmp_p);
        self.gaussian_pass(ctx, &tmp, &tmp, None, &lit, cw, ch, &lit_p);
        let up = &self.glow_exp_up;
        self.dispatch(
            ctx,
            up,
            &lit,
            &lit,
            &halo,
            w,
            h,
            bytemuck::bytes_of(&across_p),
        );
        for spent in [across, coarse, tmp, lit] {
            ctx.recycle(spent);
        }
        halo
    }

    /// The halo for a Falloff above 0: each exponential is shrunk onto its
    /// own grid, convolved there, and added back up at full size. The CPU
    /// reference is `cpu::glow_exponential`.
    pub(in crate::fx) fn glow_exponential(
        &self,
        ctx: &GpuContext,
        bright: &wgpu::Texture,
        w: u32,
        h: u32,
        octaves: &[GlowOctaveOp],
    ) -> wgpu::Texture {
        let mut halo = work_texture(ctx, w, h, "fx-glow-halo");
        let mut spare = work_texture(ctx, w, h, "fx-glow-halo");
        for (i, o) in octaves.iter().enumerate() {
            let [cw, ch] = o.grid;
            let params = |axis: u32| GlowExpParams {
                step: o.step,
                lambda: o.lambda,
                weight: o.weight,
                axis,
                first: u32::from(i == 0),
                taps: o.taps,
                reach: o.reach,
                _pad: 0.0,
            };
            let (across, across_p) = (work_texture(ctx, cw, h, "fx-glow-across"), params(0));
            let (coarse, coarse_p) = (work_texture(ctx, cw, ch, "fx-glow-coarse"), params(1));
            let lit = work_texture(ctx, cw, ch, "fx-glow-lit");
            let down = &self.glow_exp_down;
            self.dispatch(
                ctx,
                down,
                bright,
                bright,
                &across,
                cw,
                h,
                bytemuck::bytes_of(&across_p),
            );
            self.dispatch(
                ctx,
                down,
                &across,
                &across,
                &coarse,
                cw,
                ch,
                bytemuck::bytes_of(&coarse_p),
            );
            let conv = &self.glow_exp_conv;
            self.dispatch(
                ctx,
                conv,
                &coarse,
                &coarse,
                &lit,
                cw,
                ch,
                bytemuck::bytes_of(&across_p),
            );
            let up = &self.glow_exp_up;
            self.dispatch(
                ctx,
                up,
                &lit,
                &halo,
                &spare,
                w,
                h,
                bytemuck::bytes_of(&across_p),
            );
            std::mem::swap(&mut halo, &mut spare);
            // Nothing recorded after this reads them, so a later pass can.
            ctx.recycle(across);
            ctx.recycle(coarse);
            ctx.recycle(lit);
        }
        ctx.recycle(spare);
        halo
    }
}
