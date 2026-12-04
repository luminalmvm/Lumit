use std::f32::consts::{PI, TAU};

pub const OKLAB: u32 = 0;
pub const OKLCH: u32 = 1;
pub const RGB: u32 = 2;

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
pub fn mix(from: [f32; 3], to: [f32; 3], k: f32, blend: u32) -> [f32; 3] {
    let lerp = |a: [f32; 3], b: [f32; 3]| std::array::from_fn(|c| a[c] + (b[c] - a[c]) * k);
    match blend {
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
