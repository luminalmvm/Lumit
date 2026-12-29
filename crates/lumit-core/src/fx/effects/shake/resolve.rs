use super::Shake;
use crate::anim::Animation;
use crate::fx::{
    maths::shake_jump_noise, maths::shake_mb_offsets, maths::shake_noise,
    maths::shake_spread_evenly, maths::shake_twitch_gate, maths::SHAKE_MB_DEFAULT_SAMPLES,
    maths::SHAKE_MB_SAMPLES, params::ParamId, params::Value, registry::ResolveCx,
    schema::EdgesMode, schema::BLEND_FADE,
};
use crate::model::EffectValue;

/// The last stretch of Amplitude, in pixels at composition size, over which
/// Scale, Crop and Blend fade out.
const SETTLE_PX: f64 = 4.0;

pub(super) fn derived(cx: &ResolveCx<'_>, push: &mut dyn FnMut(ParamId, Value)) {
    let (e, lt) = (cx.inst, cx.lt);
    let fl = |id: &str| e.float_at_with_context(id, lt, cx.context.clone());
    let seed = e.seed_at("seed", lt).unwrap_or(0);
    // Independent noise channels sampled at local time × frequency (per
    // axis, §3.4) — deterministic, hop-free, identical on every machine
    // (§2.4). One sampler drives the frame-time wobble and the motion-blur
    // sub-frames, so they agree bit-for-bit. Phase holds the whole shake
    // back, as S_Shake's does; at 0 the base is exactly what it always was.
    // A version 1 shake still on version 1 has its Phase driven by an
    // expression, which load could not turn round, so it reads the old way.
    let ahead = if e.effect.version < 2 { 1.0 } else { -1.0 };
    let phase = ahead * fl("phase").unwrap_or(0.0);
    let at = lt + phase;
    let rate = |id: &str, or: f64| {
        let now = fl(id).unwrap_or(or);
        let mean = match e.param(id) {
            Some(EffectValue::Float(p)) => p.mean_rate(0.0, at, now),
            _ => now,
        };
        mean.max(0.0)
    };
    let freq = rate("frequency", 8.0);
    let rot_freq = rate("rot_freq", 1.0);
    let x_freq = rate("x_freq", 1.0);
    let y_freq = rate("y_freq", 1.0);
    let z_freq = rate("z_freq", 1.0);
    let base = at * freq;
    // Style: 0 Normal, 1 Twitchy, 2 Jumpy. Normal takes the same path as
    // before, and its gate is exactly 1, so an old shake keeps its bits.
    let style = match e.param("style") {
        Some(EffectValue::Choice(c)) => *c,
        _ => 0,
    };
    let drift = fl("drift").unwrap_or(0.3).clamp(0.0, 1.0);
    let centre = fl("centre_bias").unwrap_or(0.0);
    let stillness = fl("stillness").unwrap_or(0.7);
    let twitch_freq = rate("twitch_freq", 2.0);
    let sample = |channel: u32, x: f64| match style {
        2 => shake_jump_noise(seed, channel, x, drift, centre),
        _ => shake_noise(seed, channel, x),
    };

    // z (depth/scale) amount: the new id, else the old `zoom_pump` (a
    // project saved before FX-11 keeps its pump), a scale-pump per cent
    // either way.
    let z_pct = fl("z_amp").or_else(|| fl("zoom_pump")).unwrap_or(0.0) as f32;
    let z_amp = (z_pct / 100.0).clamp(0.0, 1.0);
    push(Shake::DERIVED_Z_AMP, Value::Float(z_amp));

    // The waves, as (amount, × Frequency, phase in radians) per axis in
    // the noise's order. Z's amount is a per cent like Z amount's.
    let wave = |[amount, hz, ph]: [&str; 3], per: f64| {
        (
            fl(amount).unwrap_or(0.0).max(0.0) / per,
            rate(hz, 0.5),
            fl(ph).unwrap_or(0.0).to_radians(),
        )
    };
    let waves = [
        wave(["x_wave", "x_wave_freq", "x_wave_phase"], 1.0),
        wave(["y_wave", "y_wave_freq", "y_wave_phase"], 1.0),
        wave(["rot_wave", "rot_wave_freq", "rot_wave_phase"], 1.0),
        wave(["z_wave", "z_wave_freq", "z_wave_phase"], 100.0),
    ];
    let waving = waves.iter().any(|w| w.0 > 0.0);
    // With a wave on, the random part takes its per-axis amount here, so
    // the wave can be added on top in the same units.
    let amounts = [
        fl("x_amp").unwrap_or(1.0).max(0.0),
        fl("y_amp").unwrap_or(1.0).max(0.0),
        fl("rotation").unwrap_or(1.0).max(0.0),
        f64::from(z_amp),
    ];
    if waving {
        push(Shake::DERIVED_PRESCALED, Value::Bool(true));
    }
    // Amplitude scales the twist and the zoom as well, against its default
    // of 30, so a fresh shake looks as it always did and 0 stills it. Before
    // version 3 they ignored it, and a shake load could not carry over still
    // reads that way. If its Amplitude is keyed, they hold down to its lowest
    // key above 0 and settle from there, so a fade to 0 lands still and any
    // other keyed shake keeps its bits.
    //
    // Scale, Crop and Blend have no wobble to shrink. They fade over the last
    // of the Amplitude instead, so 0 is the picture as it came in, with no jump.
    let amplitude = fl("amplitude").unwrap_or(30.0).max(0.0);
    let (twist, settle) = match (e.effect.version < 3, e.param("amplitude")) {
        (false, _) => (amplitude / 30.0, (amplitude / SETTLE_PX).min(1.0)),
        (true, Some(EffectValue::Float(p))) => match p.animation.base() {
            Animation::Keyframed(keys) => {
                let low = (keys.iter().map(|k| p.value_at(k.time.to_f64())))
                    .filter(|v| *v > 0.0)
                    .fold(f64::INFINITY, f64::min);
                (
                    (amplitude / low).min(1.0),
                    (amplitude / low.min(SETTLE_PX)).min(1.0),
                )
            }
            _ => (1.0, 1.0),
        },
        (true, _) => (1.0, 1.0),
    };
    if settle < 1.0 {
        push(BLEND_FADE, Value::Float(settle as f32));
    }
    let colours = [
        ("red_amount", "red_phase"),
        ("green_amount", "green_phase"),
        ("blue_amount", "blue_phase"),
    ]
    .map(|(a, ph)| (fl(a).unwrap_or(1.0), fl(ph).unwrap_or(0.0)));
    let randomness = fl("rgb_randomness").unwrap_or(0.0).max(0.0);
    let rgb_freq = rate("rgb_freq", 1.0);
    let split = randomness > 0.0 || colours.iter().any(|&(a, ph)| a != 1.0 || ph != 0.0);

    // The twitch gate runs on time, not on the noise base, so a
    // motion-blur sub-frame gets its time back from its base.
    // A colour's own wobble reads noise channels 16 and up, clear of the
    // ones the axes and Jumpy use.
    let noise = |b: f64, colour: Option<u32>| {
        let gate = match style {
            1 => {
                let t = if freq > 0.0 { b / freq } else { at };
                shake_twitch_gate(seed, t * twitch_freq, stillness)
            }
            _ => 1.0,
        };
        let axis = |i: u32, f: f64| match colour {
            None => sample(i, b * f) * gate,
            Some(c) => {
                (sample(i, b * f) + randomness * sample(16 + 8 * c + i, b * f * rgb_freq)) * gate
            }
        };
        let mut n = [
            axis(0, x_freq),
            axis(1, y_freq),
            axis(2, rot_freq),
            axis(3, z_freq),
        ];
        if waving {
            for (v, (k, (a, f, p))) in n.iter_mut().zip(amounts.into_iter().zip(waves)) {
                *v = *v * k + a * (std::f64::consts::TAU * f * b + p).sin();
            }
        }
        n[2] *= twist;
        n[3] *= twist;
        n
    };
    // × 1 leaves a value as it was, so a shake without Channels keeps its bits.
    let value = |n: [f64; 4], k: f64| Value::Vec4(n.map(|v| (v * k) as f32));
    push(Shake::DERIVED_NOISE, value(noise(base, None), 1.0));

    // Edges (P3): the stored Choice, else the old Auto-scale bool
    // (on → Repeat hides the border as the cover once did; off →
    // Transparent), else Repeat.
    let edge = match e.param("edge") {
        Some(EffectValue::Choice(c)) => {
            EdgesMode::from_code((*c).min(2)).unwrap_or(EdgesMode::Repeat)
        }
        _ => match e.param("auto_scale") {
            Some(EffectValue::Bool(false)) => EdgesMode::Transparent,
            _ => EdgesMode::Repeat,
        },
    };
    // Y edges ride in the bits above, plus one, so Same leaves the code
    // as it always was (cpu::bilinear_edge reads them).
    let y_edge = match e.param("y_edge") {
        Some(EffectValue::Choice(c)) => (*c).min(3),
        _ => 0,
    };
    push(
        Shake::DERIVED_EDGE,
        Value::Choice(edge.code() | (y_edge << 2)),
    );

    // The shake's own motion blur (T18): when the toggle is on and
    // the amount is non-zero, sample the wobble across the shutter for the
    // dispatch to average; off is the plain single resample (the bit-exact
    // passthrough). The centre offset is 0, so the middle sample is the
    // frame-time wobble exactly.
    let motion_blur = e.bool_of("motion_blur").unwrap_or(false);
    let mb_amount = fl("mb_amount").unwrap_or(0.5);
    // A shake saved before the Samples row keeps the nine it was made with.
    let mb_samples =
        fl("mb_samples").map_or(SHAKE_MB_DEFAULT_SAMPLES, |s| s.round().max(0.0) as usize);
    let blur = motion_blur && mb_amount > 0.0;
    let even = match style {
        2 => 0.0,
        _ => (fl("mb_even").unwrap_or(0.0) / 100.0).clamp(0.0, 1.0),
    };
    let reach = f64::from(cx.diag_px / cx.px_scale.max(f32::EPSILON)) / 12f64.sqrt();
    let moves = [amplitude, amplitude, reach.to_radians(), reach];
    let spread = |at: f64, colour: Option<u32>, count: usize| {
        let mut offsets: Vec<f64> = shake_mb_offsets(mb_amount, count).collect();
        if even > 0.0 {
            shake_spread_evenly(&mut offsets, even, |db| {
                let n = noise(at + db, colour);
                std::array::from_fn(|i| n[i] * moves[i] * if waving { 1.0 } else { amounts[i] })
            });
        }
        offsets
    };
    if split {
        // Each colour's placements in turn, a third of the set each.
        push(Shake::DERIVED_SPLIT, Value::Bool(true));
        let mut ids = Shake::DERIVED_MB_NOISE.iter();
        let now = fl("frequency").unwrap_or(8.0).max(0.0);
        for (c, (amount, ph)) in (0u32..).zip(colours) {
            // A channel's phase holds it back, as S_Shake's does.
            let at = base - ph * now;
            let placements = match blur {
                true => spread(at, Some(c), mb_samples.min(SHAKE_MB_SAMPLES / 3)),
                false => vec![0.0],
            };
            for (db, id) in placements.into_iter().zip(ids.by_ref()) {
                push(*id, value(noise(at + db, Some(c)), amount));
            }
        }
    } else if blur {
        for (id, db) in Shake::DERIVED_MB_NOISE
            .iter()
            .zip(spread(base, None, mb_samples))
        {
            push(*id, value(noise(base + db, None), 1.0));
        }
    }
}
