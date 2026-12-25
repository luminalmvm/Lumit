use super::Particulate;
use crate::fx::cpu::{curve_table, CURVE_TABLE};

pub const STEPS: usize = 32;

pub struct OverLife {
    pub drives: [u32; 4],
    pub speeds: [f32; 4],
    pub rows: [[f32; 4]; 2 * STEPS],
}

fn at(table: &[f32; CURVE_TABLE], u: f32) -> f32 {
    let x = u.clamp(0.0, 1.0) * (CURVE_TABLE - 1) as f32;
    let i = (x as usize).min(CURVE_TABLE - 2);
    let f = x - i as f32;
    table[i] + (table[i + 1] - table[i]) * f
}

impl Particulate {
    #[must_use]
    pub fn over_life(&self) -> Option<OverLife> {
        let p = &self.particle;
        let size = curve_table(&p.size_over_life);
        let opacity = curve_table(&p.life_opacity);
        let ramp = p.colour_over_life.tables(
            p.colour,
            p.end_colour,
            crate::oklab::chosen(p.colour_mixing, crate::oklab::OKLAB),
        );
        let mut rows = [[0.0; 4]; 2 * STEPS];
        for k in 0..STEPS {
            let u = k as f32 / (STEPS - 1) as f32;
            rows[k] = [at(&size, u), at(&opacity, u), 0.0, 0.0];
            rows[STEPS + k] = match ramp.as_slice() {
                [r, g, b, a] => [at(r, u), at(g, u), at(b, u), p.colour[3] * at(a, u)],
                _ => std::array::from_fn(|c| {
                    let (from, to) = (p.colour[c], p.end_colour[c]);
                    if c == 3 {
                        from
                    } else {
                        from + (to - from) * u
                    }
                }),
            };
        }
        let flat = |c: usize| rows[..STEPS].iter().all(|r| (r[c] - 1.0).abs() < 1e-6);
        let white = rows[STEPS..]
            .iter()
            .flatten()
            .all(|v| (v - 1.0).abs() < 1e-6);
        let flags = u32::from(!flat(0)) | u32::from(!flat(1)) << 1 | u32::from(!white) << 2;
        if flags == 0 {
            return None;
        }
        let ppm = self.physical_time.pixels_per_metre.max(1e-3);
        Some(OverLife {
            drives: [flags, p.size_by, p.opacity_by, p.colour_by],
            speeds: [p.speed_min / ppm, p.speed_max / ppm, 0.0, 0.0],
            rows,
        })
    }
}
