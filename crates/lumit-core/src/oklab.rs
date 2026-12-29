use std::f32::consts::{PI, TAU};

use crate::anim::{Animation, Property};

pub const OKLAB: u32 = 0;
pub const OKLCH: u32 = 1;
pub const RGB: u32 = 2;
pub const DISPLAY: u32 = 3;

const MIXING_KEY: &str = "mixing";
pub const MIXING_NAMES: [&str; 4] = ["oklab", "oklch", "rgb", "display"];

pub const PROJECT: u32 = 0;
pub const CHOSEN_RGB: u32 = 3;

#[must_use]
pub fn chosen(choice: u32, project: u32) -> u32 {
    choice.checked_sub(1).unwrap_or(project).min(RGB)
}

#[must_use]
pub fn rgb() -> u32 {
    RGB
}

#[allow(clippy::trivially_copy_pass_by_ref)]
#[must_use]
pub fn is_rgb(mode: &u32) -> bool {
    *mode == RGB
}

#[must_use]
pub fn from_linear([r, g, b]: [f32; 3]) -> [f32; 3] {
    let l = (0.412_221_46 * r + 0.536_332_54 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

#[must_use]
pub fn to_linear([l, a, b]: [f32; 3]) -> [f32; 3] {
    let l_ = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m_ = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s_ = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    [
        4.076_741_7 * l_ - 3.307_711_6 * m_ + 0.230_969_94 * s_,
        -1.268_438 * l_ + 2.609_757_4 * m_ - 0.341_319_38 * s_,
        -0.004_196_086_3 * l_ - 0.703_418_6 * m_ + 1.707_614_7 * s_,
    ]
}

#[must_use]
pub fn keyed_mixing(channels: &[Property]) -> Option<u32> {
    let name = channels.first()?.extra.get(MIXING_KEY)?.as_str()?;
    MIXING_NAMES
        .iter()
        .position(|n| *n == name)
        .map(|i| i as u32)
}

pub fn set_keyed_mixing(channels: &mut [Property], name: Option<&str>) {
    for channel in channels {
        if let Some(name) = name {
            channel.extra.insert(MIXING_KEY.into(), name.into());
        } else {
            channel.extra.remove(MIXING_KEY);
        }
    }
}

#[must_use]
pub fn mix(from: [f32; 3], to: [f32; 3], k: f32, blend: u32) -> [f32; 3] {
    let lerp = |a: [f32; 3], b: [f32; 3]| std::array::from_fn(|c| a[c] + (b[c] - a[c]) * k);
    match blend {
        DISPLAY => {
            let shown = |c: [f32; 3]| c.map(crate::fx::cpu::gradient::display_value);
            lerp(shown(from), shown(to)).map(crate::fx::cpu::gradient::linear_value)
        }
        RGB.. => lerp(from, to),
        _ if k <= 0.0 => from,
        _ if k >= 1.0 => to,
        OKLAB => to_linear(lerp(from_linear(from), from_linear(to))),
        _ => {
            let polar = |c: [f32; 3]| [c[0], c[1].hypot(c[2]), c[2].atan2(c[1])];
            let (mut a, mut b) = (polar(from_linear(from)), polar(from_linear(to)));
            if a[1] < 1e-4 {
                a[2] = b[2];
            }
            if b[1] < 1e-4 {
                b[2] = a[2];
            }
            let turn = (b[2] - a[2] + PI).rem_euclid(TAU) - PI;
            let [l, c, h] = [
                a[0] + (b[0] - a[0]) * k,
                a[1] + (b[1] - a[1]) * k,
                a[2] + turn * k,
            ];
            to_linear([l, c * h.cos(), c * h.sin()])
        }
    }
}

#[allow(clippy::cast_possible_truncation)]
pub fn mix_keys(
    channels: &[Property],
    values: &mut [f64],
    t: f64,
    mode: u32,
    read: &dyn Fn(&Property) -> f64,
) -> bool {
    let mode = keyed_mixing(channels).unwrap_or(mode);
    if mode == RGB || mode > DISPLAY || channels.len() < 3 || values.len() < 3 {
        return false;
    }
    let (mut from, mut to, mut span) = ([0.0; 3], [0.0; 3], None);
    let mut now = [0.0; 3];
    for (c, p) in channels.iter().take(3).enumerate() {
        now[c] = match &p.animation {
            Animation::Layered(stack) => stack.base.sample(t, &|_| 0.0),
            _ => values[c],
        };
        match p.animation.base() {
            Animation::Static(v) => (from[c], to[c]) = (*v, *v),
            Animation::Keyframed(keys) => {
                let next = keys.partition_point(|k| k.time.to_f64() <= t);
                let (Some(a), Some(b)) = (keys[..next].last(), keys.get(next)) else {
                    return false;
                };
                if span
                    .replace((a.time, b.time))
                    .is_some_and(|was| was != (a.time, b.time))
                {
                    return false;
                }
                (from[c], to[c]) = (a.value, b.value);
            }
            Animation::Expression(_) | Animation::Layered(_) => return false,
        }
    }
    let (mut along, mut length) = (0.0, 0.0);
    for c in 0..3 {
        let d = to[c] - from[c];
        along += (now[c] - from[c]) * d;
        length += d * d;
    }
    let k = along / length;
    if span.is_none() || !(0.0..=1.0).contains(&k) {
        return false;
    }
    let mixed = mix(from.map(|v| v as f32), to.map(|v| v as f32), k as f32, mode);
    for ((value, v), p) in values.iter_mut().zip(mixed).zip(channels) {
        *value = p.under_lanes(f64::from(v), read);
    }
    true
}

pub(crate) fn keep_rgb(e: &mut crate::model::EffectInstance) {
    let mixes = matches!(
        e.effect.match_name.as_str(),
        "gradient" | "style_gradient_overlay" | "particulate" | "label_points" | "vary_points"
    );
    if mixes && !e.params.iter().any(|p| p.id == "colour_mixing") {
        e.params.push(crate::model::EffectParam::new(
            "colour_mixing",
            crate::model::EffectValue::Choice(CHOSEN_RGB),
        ));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::model::{Document, EffectValue};

    #[test]
    fn work_saved_before_keeps_rgb_and_new_work_follows_the_project() {
        let fresh = crate::fx::builtins::instantiate("gradient").expect("gradient");
        assert_eq!(
            fresh.param("colour_mixing"),
            Some(&EffectValue::Choice(PROJECT))
        );
        let mut saved = fresh;
        saved.params.retain(|p| p.id != "colour_mixing");
        crate::fx::builtins::backfill_builtin_params(std::slice::from_mut(&mut saved));
        assert_eq!(
            saved.param("colour_mixing"),
            Some(&EffectValue::Choice(CHOSEN_RGB))
        );
        let mut old = serde_json::to_value(Document::new()).unwrap();
        old.as_object_mut().unwrap().remove("colour_mixing");
        assert_eq!(
            serde_json::from_value::<Document>(old)
                .unwrap()
                .colour_mixing,
            RGB
        );
        assert_eq!(Document::new().colour_mixing, OKLAB);
    }

    #[test]
    fn keyed_colours_blend_in_the_project_mode() {
        use crate::anim::{Animation, Keyframe, Property, SideInterp};
        let keyed = |a: f64, b: f64| {
            let key = |at: i64, value| Keyframe {
                time: crate::time::Rational::new(at, 1).unwrap(),
                value,
                interp_in: SideInterp::Linear,
                interp_out: SideInterp::Linear,
            };
            let mut p = Property::zero();
            p.animation = Animation::Keyframed(vec![key(0, a), key(2, b)]);
            p
        };
        let read = |p: &Property| p.value_at(1.0);
        let red_to_green = [keyed(1.0, 0.0), keyed(0.0, 1.0), keyed(0.0, 0.0)];
        let at = |mode| {
            let mut v = [0.5, 0.5, 0.0];
            mix_keys(&red_to_green, &mut v, 1.0, mode, &read);
            v.map(|v| v as f32)
        };
        assert_eq!(at(RGB), [0.5, 0.5, 0.0]);
        assert_eq!(at(OKLAB), mix([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], 0.5, OKLAB));
        let mut channels = red_to_green;
        set_keyed_mixing(&mut channels, Some("display"));
        let mut v = [0.5, 0.5, 0.0];
        assert!(mix_keys(&channels, &mut v, 1.0, RGB, &read));
        assert!((v[0] - 0.214_041).abs() < 1e-6 && v[0] == v[1]);
        set_keyed_mixing(&mut channels, None);
        assert!(!mix_keys(&channels, &mut v, 1.0, RGB, &read));
    }

    #[test]
    fn red_lands_where_the_reference_puts_it_and_comes_back() {
        let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3);
        assert!(near(
            from_linear([1.0, 0.0, 0.0]),
            [0.627_98, 0.224_86, 0.125_85]
        ));
        for c in [[1.0, 0.0, 0.0], [0.2, 0.7, 0.05], [3.0, 1.5, 0.5]] {
            assert!(near(to_linear(from_linear(c)), c));
        }
    }
}
