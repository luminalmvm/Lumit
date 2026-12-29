use super::cpu::blend_pixel;

pub(super) fn pixel(mode: u32, d: [f32; 4], s: [f32; 4]) -> [f32; 4] {
    if matches!(mode, 6 | 7 | 8 | 10) || s[3] <= 0.0 || (d[3] >= 1.0 && s[3] >= 1.0) {
        return blend_pixel(mode, d, s);
    }
    let (under, own) = (straight(d), straight(s));
    let b = blend_pixel(
        mode,
        [under[0], under[1], under[2], 1.0],
        [own[0], own[1], own[2], 1.0],
    );
    let met = (d[3] / s[3]).clamp(0.0, 1.0);
    let share = |c: usize| (own[c] * (1.0 - met) + b[c] * met) * s[3];
    [share(0), share(1), share(2), s[3]]
}

fn straight(c: [f32; 4]) -> [f32; 3] {
    if c[3] > 0.0 {
        [c[0] / c[3], c[1] / c[3], c[2] / c[3]]
    } else {
        [0.0; 3]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::BlendMode;

    #[test]
    fn a_soft_edge_blends_as_the_solid_part_does() {
        let (under, own) = ([0.6, 0.3, 0.1], [0.2, 0.7, 0.4]);
        let at = |c: [f32; 3], a: f32| [c[0] * a, c[1] * a, c[2] * a, a];
        let near = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5);
        for (i, mode) in BlendMode::ALL.iter().enumerate() {
            let index = i as u32;
            let alone = pixel(index, [0.0; 4], at(own, 0.5));
            assert!(
                near(alone, at(own, 0.5)),
                "{mode:?} over nothing: {alone:?}"
            );
            if *mode == BlendMode::Screen || *mode == BlendMode::LighterColour {
                continue;
            }
            let solid = pixel(index, at(under, 1.0), at(own, 1.0));
            let edge = pixel(index, at(under, 0.5), at(own, 0.5));
            let want = at([solid[0], solid[1], solid[2]], 0.5);
            assert!(near(edge, want), "{mode:?}: {edge:?} is not {want:?}");
        }
    }
}
