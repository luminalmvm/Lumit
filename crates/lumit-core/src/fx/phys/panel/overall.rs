use super::{at_least, at_most, px_per_metre, Panel};
use crate::fx::phys::palette::{hue, linear, luma, palette, tint_amount};
use crate::fx::phys::settings::{Settings, FREE, HEAT, LIT};

fn share(v: f32) -> f32 {
    (f64::from(v) / 100.0) as f32
}

fn min180(v: f32) -> f32 {
    if 180.0 <= v {
        180.0
    } else {
        v
    }
}

fn floor500(v: f32) -> f32 {
    if v <= 500.0 {
        500.0
    } else {
        v
    }
}

fn floor_f32(v: f32, floor: f32) -> f32 {
    if v <= floor {
        floor
    } else {
        v
    }
}

impl Panel {
    pub(super) fn overall(&self, out: &mut Settings) {
        let a = share(self.amount);
        let e = share(self.launch_speed);
        let l = share(self.life_scale);
        let p = share(self.spread_scale);
        out.grain_trail_rate *= a;
        out.birth_rate *= a;
        out.launch_speed *= e;
        out.shot_launch_burst *= a;
        out.grain_trail_speed *= e;
        out.split_speed *= e;
        out.atmos_blast *= e;
        out.shot_burst_speed *= e;
        out.life *= l;
        out.event_speed *= e;
        out.cone = min180(p * out.cone);
        out.cone_flat = min180(p * out.cone_flat);
        out.shot_impact_burst *= a;
        out.burn_secs *= l;
        out.grain_trail_burn *= l;
        out.grain_trail_life *= l;
        out.event2_speed *= e;

        let g = at_least(f64::from(self.particle_size) / 100.0, 0.01);
        if 1e-6 < (g - 1.0).abs() {
            let s = px_per_metre(self.scale);
            let size = at_least(f64::from(self.size), 0.0001);
            let d = at_least(f64::from(out.grain_mm) * 0.001 * s, 1e-6);
            let was = at_least(size * size, 1.0);
            let now = at_least(g * size * g * size, 1.0);
            let gain = ((d * d / was) / (d * d / now)).log2();
            out.size_at_birth = at_most(f64::from(out.size_at_birth) * g, 1000.0) as f32;
            out.size_at_death = at_most(f64::from(out.size_at_death) * g, 1000.0) as f32;
            if out.glow_kind == FREE {
                out.ramp_brightness =
                    at_most(f64::from(out.ramp_brightness) * gain.exp2(), 1e9) as f32;
            } else {
                out.ev += gain as f32;
            }
        }

        let turned = 0.01 < f64::from(self.hue).abs();
        let chosen = palette(self.colours);
        match out.glow_kind {
            HEAT => {
                out.kelvin_start = floor500(self.heat_shift + out.kelvin_start);
                out.burn_kelvin = floor500(self.heat_shift + out.burn_kelvin);
                if let Some(c) = chosen {
                    out.flame_tint = linear(c[2]);
                    out.flame_tint_amount = tint_amount(self.colours);
                }
                if turned && 0.0 < out.flame_tint_amount {
                    out.flame_tint = hue(out.flame_tint, f64::from(self.hue));
                }
            }
            FREE => {
                if let Some(c) = chosen {
                    out.ramp_birth = linear(c[0]);
                    out.ramp_second = linear(c[1]);
                    out.ramp_third = linear(c[2]);
                    out.ramp_death = linear(c[3]);
                }
                if turned {
                    let h = f64::from(self.hue);
                    out.ramp_birth = hue(out.ramp_birth, h);
                    out.ramp_second = hue(out.ramp_second, h);
                    out.ramp_third = hue(out.ramp_third, h);
                    out.ramp_death = hue(out.ramp_death, h);
                }
            }
            LIT => {
                if let Some(c) = chosen {
                    let c = linear(c[1]);
                    let lc = luma(c);
                    if 1e-6 < lc {
                        let k = luma(out.lit_albedo) / lc;
                        out.lit_albedo = c.map(|v| if 1.0 <= k * v { 1.0 } else { k * v });
                    }
                }
                if turned {
                    out.lit_albedo = hue(out.lit_albedo, f64::from(self.hue));
                }
            }
            _ => {}
        }
        if out.glow_kind == FREE {
            out.ramp_brightness = at_most(
                f64::from(out.ramp_brightness) * f64::from(self.brightness_shift).exp2(),
                1e9,
            ) as f32;
        } else {
            out.ev += self.brightness_shift;
        }

        let rise = share(self.lift);
        let ch = share(self.stir);
        let st = share(self.calm);
        let re = share(self.coupling);
        let ed = share(self.swirl_size);
        out.atmos_heat_source *= rise;
        out.rise_speed *= rise;
        out.churn *= ch;
        out.emitter_swirl *= ch;
        let (turb, swirl, detail) = if 1.0 < ch {
            let x = ch - 1.0;
            (x * 0.1 + 1.0, x * 0.3 + 1.0, x * 0.4 + 1.0)
        } else {
            let r = ch.sqrt();
            (r, ch.powf(0.6), r)
        };
        out.atmos_stir *= turb;
        out.atmos_swirls *= swirl;
        out.atmos_fine *= detail;
        out.atmos_cooling *= st;
        if 1.0 < st {
            out.atmos_damping *= st.sqrt();
        }
        out.churn_ramp *= st;
        out.churn_evolve /= floor_f32(st, 0.05);
        out.atmos_push *= re;
        out.atmos_heat *= re;
        out.atmos_stir_size = floor_f32(ed * out.atmos_stir_size, 0.01);
        out.churn_size = floor_f32(ed * out.churn_size, 0.001);
        out.atmos_fine_size = floor_f32(ed * out.atmos_fine_size, 0.003);
    }
}
