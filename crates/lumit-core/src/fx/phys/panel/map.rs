use super::{at_least, at_most, direction, px_per_metre, round_half_away, Panel};
use crate::fx::phys::material;
use crate::fx::phys::settings::{ForceShape, Settings};

fn per(v: f32) -> f32 {
    (f64::from(v) / 100.0) as f32
}

fn bool_u32(v: bool) -> u32 {
    u32::from(v)
}

fn axis_of(shape: u32, d: [f32; 3]) -> [f32; 3] {
    if shape == 1 || shape == 3 {
        return d;
    }
    let [dx, dy, dz] = d;
    let mut v = [0.0 - dz * dx, 0.0 - dy * dz, 1.0 - dz * dz];
    if v[1] * v[1] + v[0] * v[0] + v[2] * v[2] < 1e-6 {
        v = [1.0 - dx * dx, 0.0 - dy * dx, 0.0 - dz * dx];
    }
    let len = (v[1] * v[1] + v[0] * v[0] + v[2] * v[2]).sqrt();
    if 0.0 < len {
        v.map(|c| c / len)
    } else {
        v
    }
}

impl Panel {
    pub(super) fn map(&self, out: &mut Settings) {
        let s = px_per_metre(self.scale);
        let over = |v: f32| (f64::from(v) / s) as f32;
        let flip = |v: [f32; 3]| {
            [
                over(v[0]),
                (-f64::from(v[1]) / s) as f32,
                (-f64::from(v[2]) / s) as f32,
            ]
        };
        let ty = material::kind(self.material);
        let free = material::is_free(self.material);
        out.glow_kind = material::glow_kind(self.material);

        out.birth_rate = self.rate;
        out.births_from = if self.start != 0.0 || 0.0 < self.duration {
            self.start
        } else {
            -1000.0
        };
        out.births_until = if self.duration <= 0.0 {
            1e6
        } else {
            (f64::from(self.duration) + f64::from(self.start)) as f32
        };
        out.shape = self.shape.min(crate::fx::phys::emit_plan::GRID);
        let size_m = over(self.emitter_size);
        out.circle_radius = if size_m <= 0.001 { 0.001 } else { size_m };
        out.box_extent = self.box_size.map(|b| per(b) * size_m);
        let d = direction(self.direction, self.tilt);
        out.aim = d;
        out.shape_axis = axis_of(out.shape, d);
        out.cone = self.spread;
        out.cone_flat = (f64::from(self.fan_thickness) * f64::from(self.spread) / 100.0) as f32;
        out.launch_speed = over(self.speed);
        out.launch_jitter = per(self.speed_jitter);
        out.carry_motion = per(self.inherit);
        out.circle_spin = self.circle_spin;
        out.circle_push = per(self.circle_push);
        out.circle_opening = self.opening_time;
        out.circle_opening_turns = self.opening_turns;
        out.homing = bool_u32(self.converge && free);
        out.homing_reach = at_least(f64::from(self.converge_distance) / s, 0.01) as f32;
        out.homing_spiral = self.converge_spiral;
        out.shot_time = self.shot_time;
        out.shot_wobble = over(self.shot_wobble);
        out.shot_launch_burst = self.shot_launch_burst;
        out.shot_impact_burst = self.shot_impact_burst;
        out.shot_burst_speed = over(self.shot_burst_speed);
        out.origin_speed = flip(self.emitter_speed);
        out.orbit_radius = over(self.orbit_radius);
        let d_px = at_least(f64::from(out.grain_mm) * 0.001 * s, 1e-6);
        out.grain_trail_speed = over(self.grain_trail_speed);
        out.split_speed = over(self.branch_speed);
        out.rise_speed = over(self.rise_speed);
        out.rise_width = over(self.updraft_width);
        out.emitter_swirl = over(self.emitter_swirl);

        out.life = self.life;
        out.life_jitter = per(self.life_jitter);
        let size_px = at_least(f64::from(self.size), 0.0001);
        let drawn = |pct: f32| {
            at_most(
                at_least(size_px / d_px * f64::from(pct) / 100.0, 0.01),
                1000.0,
            ) as f32
        };
        out.size_at_birth = drawn(self.size_at_birth);
        out.size_at_death = drawn(self.size_at_death);
        out.grain_jitter = per(self.size_jitter);
        out.fade_in_secs = self.fade_in;
        out.fade_out_secs = per(self.fade_out);
        out.soft_edge = bool_u32(self.soft_edge);
        out.ribbon_points = round_half_away(f64::from(self.ribbon_length));
        let area = at_least(d_px * d_px / at_least(size_px * size_px, 1.0), 1e-12);
        out.ribbon_brightness = per(self.ribbon_brightness);
        out.ribbon_breadth = per(self.ribbon_breadth);
        out.ribbon_narrowing = self.ribbon_narrowing;

        let bright = f64::from(self.brightness);
        out.film_speed = 800.0;
        out.aperture = 2.8;
        if free {
            out.ramp_stops = 1;
            out.ramp_birth = self.ramp[0];
            out.ramp_second = self.ramp[1];
            out.ramp_third = self.ramp[2];
            out.ramp_death = self.ramp[3];
            out.ramp_second_at = per(self.ramp_at[0]);
            out.ramp_third_at = per(self.ramp_at[1]);
            out.ramp_brightness = at_most(bright.exp2() * 300.0 / area, 1e9) as f32;
            out.ev = 0.0;
            out.white_core = per(self.white_core);
        } else {
            let t = material::of(self.material);
            out.ev =
                ((f64::from(t.ev_offset) + bright) - (area / f64::from(t.ref_area)).log2()) as f32;
            let start = (f64::from(self.heat) * 22.0 + 800.0) as f32;
            out.kelvin_start = start;
            out.burn_kelvin = at_most(
                at_least(f64::from(start) + f64::from(self.burning_offset), 300.0),
                8000.0,
            ) as f32;
            out.cool_rate = ((f64::from(self.cooling) - 50.0) / 25.0).exp2() as f32;
            if ty == 1 || ty == 2 {
                out.flame_tint = self.flame_tint;
                out.flame_tint_amount = per(self.tint_amount);
            } else {
                out.lit_albedo = self.ramp[0].map(|c| if 1.0 <= c { 1.0 } else { c });
                out.lit_lux = 2000.0;
            }
        }
        out.twinkle = per(self.twinkle);
        out.speed_tint_amount = per(self.speed_tint_amount);
        out.slow_colour = self.slow_colour;
        out.fast_colour = self.fast_colour;
        out.speed_brightness = per(self.speed_brightness);
        out.slow_speed = over(self.slow_speed);
        out.fast_speed = over(self.fast_speed);

        let d_m = f64::from(out.grain_mm) * 0.001;
        let heavier = 10f64.powf(f64::from(self.weight) * 6.0 / 100.0);
        out.drag_scale = at_most(
            at_least(
                f64::from(out.grain_density) * d_m * d_m / 0.000324 / (heavier * 0.0001),
                0.0001,
            ),
            10000.0,
        ) as f32;
        out.gravity = [0.0, (f64::from(self.gravity) * -9.81 / 100.0) as f32, 0.0];
        let wind = over(self.wind_speed);
        let wd = direction(self.wind_direction, self.wind_tilt);
        out.wind = wd.map(|c| ((f64::from(wind * c) * 10000.0).round() / 10000.0) as f32);
        out.churn = over(self.turbulence);
        out.churn_size = at_least(f64::from(self.turbulence_size) / s, 0.001) as f32;
        out.churn_evolve = self.turbulence_evolve;
        out.churn_detail = round_half_away(f64::from(self.turbulence_detail)).clamp(1, 6);
        out.churn_curl = self.turbulence_curl;
        out.churn_ramp = self.turbulence_ramp;

        for ((slot, shape), f) in out
            .force_slots
            .iter_mut()
            .zip(out.force_forms.iter_mut())
            .zip(self.forces.iter())
        {
            let kind = f.kind.min(9);
            slot.what = kind;
            slot.at = flip(f.offset);
            slot.towards = direction(f.direction, f.tilt);
            slot.power = if kind == 6 {
                (f64::from(f.strength) / 100.0 * 0.405) as f32
            } else {
                over(f.strength)
            };
            slot.reach = at_least(f64::from(f.radius) / s, 0.01) as f32;
            *shape = ForceShape::DEFAULT;
            if kind != 0 {
                shape.centre = per(f.core);
                shape.span = at_least(f64::from(f.length) / s, 0.0) as f32;
                shape.fade = per(f.falloff);
                shape.hold = per(f.hold);
                shape.jitter = per(f.jitter);
                if kind == 3 {
                    shape.first = per(f.draw_in);
                    shape.second = per(f.rise);
                }
                if kind == 5 {
                    shape.first = per(f.fan);
                }
                if kind == 4 && 0.0001 < (f64::from(f.swirl_size) - 33.333_333_333_333_336).abs() {
                    shape.first = per(f.swirl_size);
                }
            }
        }

        out.atmos_model = bool_u32(self.simulated);
        out.atmos_fit = bool_u32(self.fit_box);
        out.atmos_cells = round_half_away(f64::from(self.cells)).clamp(16, 320);
        out.atmos_box = self.air_box.map(over);
        out.atmos_shift = flip(self.atmos_shift);
        out.atmos_follow = bool_u32(self.box_follows);
        out.atmos_blast = over(self.blast);
        out.atmos_blast_radius = at_least(f64::from(self.blast_radius) / s, 0.01) as f32;
        out.atmos_blast_secs = self.blast_time;
        out.atmos_heat_source = (f64::from(self.heat_source) * 30.0) as f32;
        out.atmos_heat_source_size = at_least(f64::from(self.heat_source_size) / s, 0.01) as f32;
        out.atmos_lift = self.rise_strength;
        out.atmos_rise_axis = if self.heat_with_emitter { d } else { [0.0; 3] };
        out.atmos_swirls = self.swirls;
        out.atmos_stir = over(self.stirring);
        out.atmos_stir_size = at_least(f64::from(self.stirring_size) / s, 0.01) as f32;
        out.atmos_fine = self.fine_detail;
        out.atmos_fine_size = at_least(f64::from(self.fine_detail_size) / s, 0.003) as f32;
        out.atmos_push = self.push;
        out.atmos_heat = self.atmos_heat;
        out.atmos_wake = self.wake;
        out.atmos_damping = self.damping;
        out.atmos_cooling = self.atmos_cooling;
        out.atmos_stir_fade = self.stirring_decay;
        out.atmos_heat_flicker = self.heat_flicker;

        out.floor_on = bool_u32(self.floor);
        out.bounciness = per(self.bounce);
        out.bounce_jitter = per(self.bounce_jitter);
        out.grip = per(self.friction);
        out.scuff = per(self.roughness);
        out.shatter = per(self.shatter);
        out.shatter_fragments = self.fragments;
        out.mirror_on = bool_u32(self.reflections);
        out.mirror_in = self.reflect_in.min(2) as i32;
        out.mirror_strength = per(self.reflection);
        out.mirror_fresnel = per(self.fresnel);
        out.mirror_falloff = over(self.reflection_falloff);
        out.mirror_blur = per(self.reflection_blur);
        out.surface_sets = i32::from(1 <= self.map_affects);
        out.surface_invert = bool_u32(self.invert_map);
        out.show_only = self.show_only.min(5);

        let [e1, e2] = self.events;
        out.event_on = e1.kind.min(3);
        out.event_age = e1.age;
        out.event_count = e1.count;
        out.event_speed = over(e1.speed);
        out.event_carry = per(e1.inherit);
        out.event_size = per(e1.size);
        out.event_kelvin = e1.heat;
        out.event_life = e1.life;
        out.event2_on = e2.kind.min(3);
        out.event2_age = e2.age;
        out.event2_count = e2.count;
        out.event2_speed = over(e2.speed);
        out.event2_carry = per(e2.inherit);
        out.event2_size = per(e2.size);
        out.event2_kelvin = e2.heat;
        out.event2_life = e2.life;

        out.sim_speed = per(self.time_speed);
        out.real_time_blur = per(self.real_time_blur);
        out.warm_up = self.warm_up;
        out.show_flow = self.show_flow.min(2) as i32;
        out.flow_length = self.flow_length;
        out.flow_lines = per(self.flow_lines);
    }
}
