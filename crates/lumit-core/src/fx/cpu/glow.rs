use super::{
    glow_exp_conv, glow_grid, glow_octaves, glow_tent, glow_up_add, GlowOctave, GLOW_CORE,
    GLOW_REACH,
};
use crate::fx::maths::{glow_bright, glow_gate};

pub fn glow_seed(
    src: &[f32],
    whole_colour: bool,
    threshold: f32,
    knee: f32,
    matte: &[f32],
) -> Vec<f32> {
    let mut seed = vec![0.0f32; src.len()];
    for (i, (out, px)) in seed
        .chunks_exact_mut(4)
        .zip(src.chunks_exact(4))
        .enumerate()
    {
        let k = if matte.is_empty() {
            1.0
        } else {
            super::matte_strength(matte, i * 4)
        };
        let gate = glow_gate(px[0].max(px[1]).max(px[2]) * k, threshold, knee);
        for (o, x) in out.iter_mut().zip(px) {
            *o = if whole_colour {
                (x * k).max(0.0) * gate
            } else {
                glow_bright(x * k, threshold, knee)
            };
        }
    }
    seed
}

pub const GLOW_CORES: i32 = 4;
pub const GLOW_CORE_REACH: f32 = 6.0;
pub const GLOW_CORE_FLOOR: f32 = 2.0;

pub(super) fn glow_octave(lambda: f32, weight: f32, cap: f32) -> GlowOctave {
    let step = lambda.clamp(1.0, cap);
    let l = (lambda / step).max(1e-3);
    GlowOctave {
        step,
        lambda: l,
        reach: GLOW_REACH * l,
        taps: ((GLOW_REACH * l).ceil() as i32).min(GLOW_REACH as i32),
        weight,
    }
}

pub fn glow_spread(radius_px: f32, falloff: f32, core: f32, w: u32, h: u32) -> Vec<GlowOctave> {
    let mut rings = glow_octaves(radius_px, falloff, w, h).to_vec();
    if core <= 0.0 {
        return rings;
    }
    let cap = (2.0 * w.max(h) as f32).max(1.0);
    let widest = radius_px.max(0.0) * GLOW_CORE;
    let floor = GLOW_CORE_FLOOR.min(widest);
    let (mut share, mut lambda) = (rings[0].weight, widest);
    let mut total = 1.0f32;
    for _ in 0..GLOW_CORES {
        share *= core.min(1.0);
        total += share;
        let narrower = (0.5 * lambda).max(floor);
        if narrower < lambda {
            rings.insert(0, glow_octave(narrower, 0.0, cap));
            lambda = narrower;
        }
        rings[0].weight += share;
    }
    rings.retain(|o| o.weight > 0.0);
    let last = rings.len().saturating_sub(1);
    for (i, o) in rings.iter_mut().enumerate() {
        o.weight /= total;
        if i < last {
            o.reach = GLOW_CORE_REACH * o.lambda;
            o.taps = o.taps.min(o.reach.ceil() as i32);
        }
    }
    rings
}

pub fn glow_chained(seed: &[f32], w: u32, h: u32, rings: &[GlowOctave]) -> Vec<f32> {
    let full = (w as usize, h as usize);
    let mut halo = vec![0.0f32; seed.len()];
    let mut wider: Option<(Vec<f32>, (usize, usize), f32)> = None;
    for o in rings.iter().rev() {
        let grid = (glow_grid(w, o.step) as usize, glow_grid(h, o.step) as usize);
        let across = glow_tent(seed, full, (grid.0, full.1), o.step, true);
        let coarse = glow_tent(&across, (grid.0, full.1), grid, o.step, false);
        let mut lit = glow_exp_conv(&coarse, grid.0, grid.1, o);
        lit.iter_mut().for_each(|v| *v *= o.weight);
        if let Some((sum, size, step)) = &wider {
            glow_up_add(&mut lit, grid, sum, *size, step / o.step, 1.0);
        }
        wider = Some((lit, grid, o.step));
    }
    if let Some((sum, size, step)) = &wider {
        glow_up_add(&mut halo, full, sum, *size, *step, 1.0);
    }
    halo
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_glow_keeps_its_look_and_a_new_one_keeps_each_colour() {
        use crate::fx::builtins::{backfill_builtin_params, instantiate};
        use crate::model::EffectValue;
        let fresh = instantiate("glow").expect("glow");
        assert_eq!(fresh.param("threshold_on"), Some(&EffectValue::Choice(0)));
        let mut saved = fresh;
        let grown = ["threshold_on", "falloff", "core", "rolloff"];
        saved.params.retain(|p| !grown.contains(&p.id.as_str()));
        backfill_builtin_params(std::slice::from_mut(&mut saved));
        assert_eq!(saved.param("threshold_on"), Some(&EffectValue::Choice(1)));
        for id in ["falloff", "core", "rolloff"] {
            let Some(EffectValue::Float(row)) = saved.param(id) else {
                panic!("{id} is missing");
            };
            assert_eq!(row.value_at(0.0), 0.0, "{id}");
        }

        let orange = [1.0f32, 0.3, 0.02, 1.0];
        assert_eq!(glow_seed(&orange, true, 0.8, 0.25, &[]), orange);
        assert_eq!(glow_seed(&orange, false, 0.8, 0.0, &[])[1], 0.0);
        let dim = [0.5f32, 0.3, 0.02, 1.0];
        assert_eq!(glow_seed(&dim, true, 0.8, 0.25, &[]), [0.0; 4]);

        for (falloff, core) in [(0.0, 0.5), (1.0, 1.0), (3.0, 0.2)] {
            let rings = glow_spread(24.0, falloff, core, 1920, 1080);
            let light: f32 = rings.iter().map(|o| o.weight).sum();
            assert!((light - 1.0).abs() < 1e-5, "{falloff} {core}: {light}");
        }
    }
}
