//! Scanlines (docs/08 §3.12): the pointwise periodic darken of a CRT line
//! pattern, rolling if asked.
//!
//! **In plain terms.** Two of the three numbers the kernel wants are not
//! controls. The roll offset is *where the pattern has scrolled to by now*, a
//! product of the roll speed, the clock and the line period — and the darkening
//! strength has a migration folded into it, because a project saved before
//! FX-13 carries a separate Darkness dial that no longer exists as a row.
//! Both are worked out at resolve time through the one hook that sees the clock
//! and the stored instance ([`EffectDef::resolve_derived`]) and handed to
//! the kernel as plain numbers, exactly as the hand-written resolve arm handed
//! them over before.

use crate::anim::Animation;
use crate::fx::{
    cpu, params::ParamId, params::Params, params::Value, registry::EffectDef,
    registry::EffectMetadata, registry::ResolveCx, schema::EffectSchema,
};
use crate::model::{EffectInstance, EffectValue};
use lumit_fx_macros::Effect;

#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "scanlines",
    label = "Scanlines",
    version = 2,
    category = Distortion,
    // No hash, no seed: a pointwise darken read straight from the input pixel,
    // never a neighbour, so the region of interest is exact.
    cost = Cheap,
    roi = Exact,
    // The matte scales the displacement, inside the kernel (the owner's rule
    // for mattes); the generic strength dissolve does not also run.
    matte = (
        "matte",
        "widens Line period per pixel: white keeps the set period, grey spreads \
         the lines apart, black spreads them too far to see",
    ),
)]
pub struct Scanlines {
    /// The single dial (FX-13): 0..1 is how dark the dark lines get — 0
    /// is the bit-exact passthrough (pinned by test), 1 takes them to black.
    /// Collapses the old Intensity × Darkness pair into one control; an old
    /// project's Darkness folds into it at resolve, which is why the number the
    /// kernel reads is [`Scanlines::DERIVED_INTENSITY`] rather than this row.
    #[slider(min = 0.0, max = 1.0, default = 0.35, hard_min = 0.0, hard_max = 1.0, unit = Raw)]
    pub intensity: f32,

    /// px@comp: the deliberately pixel-scale scanline pitch. Declared `Px`, so
    /// the resolve step scales it by the §2.3 preview factor and
    /// [`ResolvedStack::rescale_spatial`](crate::fx::params::ResolvedStack::
    /// rescale_spatial) moves it again if the stack is reused at another size —
    /// which the old `rescale_px` did *not* do for this effect, so a scanlined
    /// adjustment layer under a reduced-resolution preview kept comp-sized lines
    /// while every other spatial value shrank. The unit states it once and the
    /// generic pass cannot forget it.
    #[slider(
        label = "Line period",
        min = 1.0,
        max = 20.0,
        default = 3.0,
        hard_min = 1.0,
        unit = Px
    )]
    pub scanline_period: f32,

    /// Lines (periods) per second; either direction. What it *produces*
    /// — the pattern's pixel offset this frame — is
    /// [`Scanlines::DERIVED_ROLL_PX`].
    #[slider(label = "Roll speed", min = -30.0, max = 30.0, default = 0.0, unit = Raw)]
    pub scanline_roll: f32,

    /// Alternates which half of each period darkens on odd periods: the classic
    /// interlaced-field look.
    #[toggle(label = "Interlace offset", default = false)]
    pub scanline_interlace: bool,

    #[slider(
        min = 0.0,
        max = 100.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub mix: f32,
}

impl Scanlines {
    /// The darkening strength this instance actually renders with, 0..1 — the
    /// Intensity row with an old project's Darkness folded in. Never a
    /// panel row: it is what the stored parameters *produce*.
    pub const DERIVED_INTENSITY: ParamId = ParamId::new("derived.intensity");

    /// The pattern's pixel offset at this frame (roll speed × layer time × line
    /// period), so the kernel never sees raw time or does its own time maths
    /// (§2.4). Never a panel row.
    ///
    /// This is in **raster pixels**, and a derived id carries no declared
    /// unit, so [`ScanlinesDef::derived_spatial`] names it and
    /// [`ResolvedStack::rescale_spatial`](crate::fx::params::ResolvedStack::rescale_spatial)
    /// moves it with `scanline_period` — a stack resolved against one raster
    /// and reused at another (a precomp realised at a second size) rolls to
    /// the same phase it would have resolved to there. Before that the period
    /// moved and the roll stayed, and the phase shifted with the size.
    pub const DERIVED_ROLL_PX: ParamId = ParamId::new("derived.roll_px");

    const DERIVED_PX_SCALE: ParamId = ParamId::new("derived.px_scale");

    pub fn rows_of(p: Params<'_>) -> [f32; 2] {
        let scale = p.float(Self::DERIVED_PX_SCALE, 1.0);
        if scale >= 1.0 {
            return [1.0, 0.0];
        }
        let top = crate::fx::schema::frame_rect(p).map_or(0.0, |[_, top, ..]| top);
        [1.0 / scale.max(1e-3), top]
    }

    pub fn derived_of(p: Params<'_>) -> (f32, f32) {
        let top = crate::fx::schema::frame_rect(p).map_or(0.0, |[_, top, ..]| top);
        (
            p.float(Self::DERIVED_INTENSITY, 0.0),
            p.float(Self::DERIVED_ROLL_PX, 0.0) - top,
        )
    }

    /// What the kernel wants (docs/impl/effect-registry.md §2.4). `intensity`
    /// and `roll_px` come from the bag rather than from declared rows because
    /// they are functions of the clock and of a parameter that no longer exists
    /// — [`ScanlinesDef::resolve_derived`] computed them. The period floors at
    /// one full-size pixel, so the kernel never divides by zero.
    pub fn packed(
        self,
        intensity: f32,
        roll_px: f32,
        rows: [f32; 2],
    ) -> (f32, f32, f32, bool, f32) {
        (
            intensity,
            self.scanline_period.max(1.0 / rows[0]),
            roll_px,
            self.scanline_interlace,
            (self.mix / 100.0).clamp(0.0, 1.0),
        )
    }
}

/// How much of row `y` is lit. `rows` is how many full-size rows it covers and
/// where the layer starts, so a smaller preview is as bright as the full size.
#[must_use]
pub fn lit(y: u32, roll: f32, period: f32, interlace: bool, rows: [f32; 2]) -> f32 {
    let [span, top] = rows;
    let n = (span - 0.01).ceil().clamp(1.0, 16.0);
    let mut lit = 0.0;
    for j in 0..n as u32 {
        let (mut at, mut nudge) = (y as f32 + 0.5, 0.0);
        if span > 1.0 {
            let row = ((y as f32 - top + (j as f32 + 0.5) / n) * span).floor() + 0.5;
            (at, nudge) = (row / span + top, 1e-4);
        }
        let cell = (at + roll) / period + nudge;
        let odd = (cell.floor() as i64).rem_euclid(2) != 0;
        if (cell - cell.floor() < 0.5) != (interlace && odd) {
            lit += 1.0;
        }
    }
    lit / n
}

pub struct ScanlinesDef;

impl EffectDef for ScanlinesDef {
    fn schema(&self) -> &'static EffectSchema {
        &<Scanlines as EffectMetadata>::SCHEMA
    }

    /// The folded intensity and the rolled offset — the whole of what the old
    /// resolve arm did beyond reading its rows, moved unchanged.
    ///
    /// The fold: an old project also carried a separate Darkness parameter
    /// (0..100), which is **not** a schema row and so cannot come out of the
    /// bag; read from the instance here, the loaded look is the old Intensity ×
    /// Darkness product exactly. A new project has no Darkness parameter, so the
    /// raw Intensity stands.
    ///
    /// The roll: `roll_speed × lt × period_px`, every step in `f64` and the
    /// period floored to a pixel *before* the product, exactly as the arm
    /// ordered it — f32 time would round differently near a tick boundary than
    /// f64 does, which is why the offset is precomputed rather than left to the
    /// kernel (§2.4).
    fn resolve_derived(&self, cx: &ResolveCx<'_>, push: &mut dyn FnMut(ParamId, Value)) {
        let (e, lt) = (cx.inst, cx.lt);
        let fl = |id: &str| e.float_at_with_context(id, lt, cx.context.clone());
        let raw = fl("intensity").unwrap_or(0.35);
        let folded = match fl("scanline_darkness") {
            Some(darkness_pct) => raw * (darkness_pct / 100.0),
            None => raw,
        };
        push(
            Scanlines::DERIVED_INTENSITY,
            Value::Float((folded as f32).clamp(0.0, 1.0)),
        );
        push(Scanlines::DERIVED_PX_SCALE, Value::Float(cx.px_scale));
        let period_px = (fl("scanline_period").unwrap_or(3.0) as f32).max(1.0) * cx.px_scale;
        let roll_speed = e
            .mean_rate("scanline_roll", (0.0, lt), cx.context.clone())
            .unwrap_or(0.0);
        push(
            Scanlines::DERIVED_ROLL_PX,
            Value::Float((roll_speed * lt * f64::from(period_px)) as f32),
        );
    }

    fn moves_with_time(&self, inst: &EffectInstance) -> bool {
        match inst.param("scanline_roll") {
            Some(EffectValue::Float(p)) => !matches!(p.animation, Animation::Static(v) if v == 0.0),
            _ => false,
        }
    }

    /// The roll offset is a raster-pixel length; the intensity is not.
    fn derived_spatial(&self) -> &'static [ParamId] {
        &[Scanlines::DERIVED_ROLL_PX, Scanlines::DERIVED_PX_SCALE]
    }

    fn apply_cpu(&self, rgba: &mut [f32], w: u32, h: u32, p: Params<'_>) {
        let (i, r) = Scanlines::derived_of(p);
        let rows = Scanlines::rows_of(p);
        let (intensity, period, roll, interlace, mix) = Scanlines::read(p).packed(i, r, rows);
        cpu::scanlines_matted(
            rgba,
            w,
            h,
            intensity,
            period,
            roll,
            interlace,
            mix,
            &[],
            rows,
        );
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn a_smaller_preview_is_as_bright_as_the_full_size() {
        let mean = |scale: f32, period: f32, roll: f32| {
            let rows = [1.0 / scale, 0.0];
            let h = (120.0 * scale).round() as u32;
            let lit = |y| lit(y, roll * scale, period * scale, false, rows);
            (0..h).map(lit).sum::<f32>() / h as f32
        };
        for (period, roll) in [(3.0, 0.0), (3.0, 7.0), (4.0, 1.5), (8.0, -5.0)] {
            let full = mean(1.0, period, roll);
            for scale in [0.5, 1.0 / 3.0, 0.25, 0.125] {
                let small = mean(scale, period, roll);
                assert!(
                    (small - full).abs() < 1e-3,
                    "{period} at {scale}: {small} not {full}"
                );
            }
        }
    }
}
