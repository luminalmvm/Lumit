use std::sync::Arc;

use super::{Animation, Property};
use crate::expression::{ExpressionContext, OnLayer};
use crate::fx::effects::film_strip;
use crate::model::{EffectInstance, EffectParam, EffectValue};

const JUST_BEFORE: f64 = 1.0e-9;

impl Property {
    #[must_use]
    pub fn run(&self, lt: f64) -> f64 {
        if !self.adds_up() {
            return self.value_at(lt) * lt;
        }
        let (from, to, sign) = if lt >= 0.0 {
            (0.0, lt, 1.0)
        } else {
            (lt, 0.0, -1.0)
        };
        let mut cuts = vec![from];
        self.animation.visit_live_times(&mut |time| {
            let at = time.to_f64();
            if at > from && at < to {
                cuts.push(at);
            }
        });
        if matches!(self.animation, Animation::Layered(_)) {
            cuts.sort_by(f64::total_cmp);
            cuts.dedup();
        }
        cuts.push(to);
        sign * cuts
            .windows(2)
            .map(|w| self.simpson(w[0], w[1]))
            .sum::<f64>()
    }

    fn simpson(&self, a: f64, b: f64) -> f64 {
        const N: usize = 16;
        let h = (b - a) / N as f64;
        let sum: f64 = (0..=N)
            .map(|i| {
                let (weight, at) = match i {
                    0 => (1.0, a),
                    N => (1.0, b - (b - a) * JUST_BEFORE),
                    i if i % 2 == 1 => (4.0, a + h * i as f64),
                    i => (2.0, a + h * i as f64),
                };
                weight * self.value_at(at)
            })
            .sum();
        sum * h / 3.0
    }

    #[must_use]
    pub fn adds_up(&self) -> bool {
        self.animation.is_keyed() && !self.animation.base().has_expression()
    }

    #[must_use]
    pub fn mean_rate(&self, from: f64, to: f64, now: f64) -> f64 {
        if to == from || !self.adds_up() {
            return now;
        }
        (self.run(to) - self.run(from)) / (to - from)
    }
}

impl EffectInstance {
    #[must_use]
    pub fn mean_rate(
        &self,
        id: &str,
        (from, to): (f64, f64),
        context: Arc<ExpressionContext>,
    ) -> Option<f64> {
        let EffectValue::Float(p) = self.param(id)? else {
            return None;
        };
        let now = p.value_in(to, &context);
        let _on = (p.animation.has_expression()).then(|| OnLayer::at(context, to));
        Some(p.mean_rate(from, to, now))
    }
}

#[must_use]
pub fn travelled(
    e: &EffectInstance,
    row: &EffectParam,
    lt: f64,
    context: &Arc<ExpressionContext>,
) -> Vec<f64> {
    if film_strip::live(e) {
        let _on = OnLayer::at(Arc::clone(context), lt);
        return film_strip::reel::run_by(e, &row.id, lt);
    }
    let (name, id) = (e.effect.match_name.as_str(), row.id.as_str());
    let EffectValue::Float(track) = &row.value else {
        return Vec::new();
    };
    if !track.adds_up() {
        return Vec::new();
    }
    let _on = (track.animation.has_expression()).then(|| OnLayer::at(Arc::clone(context), lt));
    let at = |id: &str| e.float_at(id, lt).unwrap_or(0.0);
    let to = match (name, id) {
        ("shake", "frequency" | "rot_freq" | "x_freq" | "y_freq" | "z_freq" | "twitch_freq") => {
            let ahead = if e.effect.version < 2 { 1.0 } else { -1.0 };
            lt + ahead * at("phase")
        }
        ("flicker", "speed") => lt + at("time_offset"),
        ("wave_warp" | "ripple", "wave_speed")
        | ("cloud" | "energy_line", "wind_speed")
        | ("energy_line", "flicker_speed" | "distortion_speed")
        | ("film", "weave_speed")
        | ("tv_signal", "time_rate" | "warp_speed")
        | ("scanlines", "scanline_roll")
        | ("sprite_flare", "flicker_speed")
        | ("vary_points" | "pick_points", "noise_speed")
        | ("label_points", "scramble_rate")
        | ("scribble", "wiggles_per_second")
        | ("light_leak", "drift")
        | ("shatter_burst", "tumble" | "spin")
        | ("holographic_foil" | "hologram", "auto_tilt_speed")
        | ("random" | "colour_cycle", "rate")
        | ("oscillator" | "value_noise" | "wiggle", "frequency")
        | ("time" | "timewarp", "speed")
        | ("jolt", "rate") => lt,
        _ => return Vec::new(),
    };
    vec![track.run(to)]
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
