pub const COLDEST: f32 = 400.0;
pub const HOTTEST: f32 = 8000.0;
pub const ENTRIES: usize = 4096;

const HC: f64 = 1.986_445_857_148_928_6e-25;
const BOLTZMANN: f64 = 1.380_649e-23;
const TWO_HC2: f64 = 1.191_042_972_397_188_4e-16;

struct Line {
    lk: f64,
    planck: f64,
    xyz: [f64; 3],
}

fn lobe(lambda: f64, mu: f64, below: f64, above: f64) -> f64 {
    let t = (lambda - mu) / if mu <= lambda { above } else { below };
    (t * -0.5 * t).exp()
}

fn lines() -> Vec<Line> {
    (360..=830)
        .map(|nm| {
            let lambda = f64::from(nm);
            let l = lambda * 1e-9;
            let x = (lobe(lambda, 442.0, 16.0, 26.7) * 0.362
                + lobe(lambda, 599.8, 37.9, 31.0) * 1.056)
                - lobe(lambda, 501.1, 20.4, 26.2) * 0.065;
            let y =
                lobe(lambda, 530.9, 16.3, 31.1) * 0.286 + lobe(lambda, 568.8, 46.9, 40.5) * 0.821;
            let z =
                lobe(lambda, 459.0, 26.0, 13.8) * 0.681 + lobe(lambda, 437.0, 11.8, 36.0) * 1.217;
            Line {
                lk: l * BOLTZMANN,
                planck: TWO_HC2 / (l * l * l * l * l),
                xyz: [x, y, z],
            }
        })
        .collect()
}

fn rgb(lines: &[Line], kelvin: f64) -> [f64; 3] {
    let mut xyz = [0.0f64; 3];
    for line in lines {
        let e = HC / (line.lk * kelvin);
        let b = if e <= 700.0 {
            (line.planck / e.exp_m1()) * 1e-9
        } else {
            0.0
        };
        for (sum, w) in xyz.iter_mut().zip(line.xyz) {
            *sum += b * w;
        }
    }
    let [x, y, z] = xyz.map(|v| v * 683.0);
    [
        (x * 3.240_454_2 - y * 1.537_138_5) - z * 0.498_531_4,
        (y * 1.876_010_8 - x * 0.969_266) + z * 0.041_556,
        (x * 0.055_643_4 - y * 0.204_025_9) + z * 1.057_225_2,
    ]
}

#[must_use]
pub fn table(neutral_kelvin: f32) -> Vec<[f32; 3]> {
    table_between(neutral_kelvin, COLDEST, HOTTEST, ENTRIES)
}

#[must_use]
pub fn table_between(
    neutral_kelvin: f32,
    coldest: f32,
    hottest: f32,
    entries: usize,
) -> Vec<[f32; 3]> {
    let lines = lines();
    let w = rgb(&lines, f64::from(neutral_kelvin));
    let luma = w[0] * 0.2126 + w[1] * 0.7152 + w[2] * 0.0722;
    let [gr, gg, gb] = w.map(|c| if c > 0.0 { luma / c } else { 0.0 });
    let span = hottest - coldest;
    let steps = entries.saturating_sub(1).max(1) as f64;
    (0..entries)
        .map(|i| {
            let kelvin = f64::from(i as f32 * span) / steps + f64::from(coldest);
            let [r, g, b] = rgb(&lines, kelvin);
            [gr * r, gg * g, gb * b].map(|v| v.max(0.0) as f32)
        })
        .collect()
}

#[must_use]
pub fn at(table: &[[f32; 3]], kelvin: f32) -> [f32; 3] {
    if kelvin.is_nan() || kelvin <= COLDEST {
        return [0.0; 3];
    }
    let x = ((kelvin + -COLDEST) * 0.538_815_8).min(4094.999);
    let i = x as usize;
    let f = x - i as f32;
    match (table.get(i), table.get(i + 1)) {
        (Some(lo), Some(hi)) => [0, 1, 2].map(|c| f * (hi[c] - lo[c]) + lo[c]),
        _ => [0.0; 3],
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_reference_table_at_5600_kelvin() {
        let t = table(5600.0);
        assert_eq!(t.len(), ENTRIES);
        for (i, want) in [
            (100, [1.221_219_35e-6, 0.0, 0.0f64]),
            (997, [3_674_189.25, 1_383_320.5, 160_161.906]),
            (3000, [2.065_868_93e9, 2.152_161_54e9, 2.302_080_51e9]),
            (4095, [5.575_879_17e9, 6.773_239_81e9, 9.340_470_27e9]),
        ] {
            for (got, want) in t[i].iter().zip(want) {
                let got = f64::from(*got);
                assert!(
                    (got - want).abs() <= want * 1e-6,
                    "entry {i}: {got} against {want}"
                );
            }
        }
    }
}
