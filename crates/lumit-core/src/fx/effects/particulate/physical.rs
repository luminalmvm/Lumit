use super::rows_flakes::FLAKES;
use super::Particulate;
use crate::fx::phys::panel::{Panel, PanelEvent, PanelForce};
use crate::fx::phys::settings::Settings;

pub const DETAIL_CELLS: [i32; 4] = [64, 128, 200, 320];

fn detail_cells(detail: u32, cells: i32) -> f32 {
    DETAIL_CELLS.get(detail as usize).copied().unwrap_or(cells) as f32
}

fn rgb(c: [f32; 4]) -> [f32; 3] {
    [c[0], c[1], c[2]]
}

impl Particulate {
    #[must_use]
    pub fn physical_settings(&self, px_scale: f32) -> Settings {
        self.physical_settings_with(px_scale, &[])
    }

    #[must_use]
    pub fn inline_force(&self, px_scale: f32) -> PanelForce {
        let k = if px_scale > 0.0 { 1.0 / px_scale } else { 1.0 };
        let e = &self.physical_emitter;
        let m = &self.physical_motion;
        PanelForce {
            kind: m.force_kind,
            offset: [
                e.emitter_position_x + m.force_offset_x,
                e.emitter_position_y + m.force_offset_y,
                e.emitter_position_z + m.force_offset_z,
            ]
            .map(|v| v * k),
            direction: m.force_direction,
            tilt: m.force_tilt,
            strength: m.force_strength * k,
            radius: m.force_radius * k,
            length: m.force_length * k,
            falloff: m.force_falloff,
            hold: m.force_hold,
            jitter: m.force_jitter,
            draw_in: m.force_draw_in,
            rise: m.force_rise,
            fan: m.force_fan,
            swirl_size: m.force_swirl_size,
            core: m.force_centre,
        }
    }

    #[must_use]
    pub fn physical_settings_with(&self, px_scale: f32, placed: &[PanelForce]) -> Settings {
        let k = if px_scale > 0.0 { 1.0 / px_scale } else { 1.0 };
        let o = &self.overall;
        let e = &self.physical_emitter;
        let p = &self.physical_particle;
        let c = &self.physical_colour;
        let m = &self.physical_motion;
        let t = &self.physical_time;
        let f = &self.physical_floor;
        let v = &self.physical_events;
        let a = &self.physical_atmosphere;
        let l = &self.physical_lit;
        let fl = &self.physical_flakes;
        let sh = &self.physical_shapes;
        let y = &self.physical_layer;
        let lens = &self.physical_lens;
        let scale = t.pixels_per_metre * k;
        let metres = |px: f32| (f64::from(px * k) / f64::from(scale.max(0.001))) as f32;
        let share = |v: f32| (v / 100.0).clamp(0.0, 1.0);
        let ways = [
            share(m.physical_separation),
            share(m.physical_alignment),
            share(m.physical_cohesion),
        ];
        let flocks = ways.iter().sum::<f32>() > 0.0;

        let mut s = Settings {
            step_rate: t.step_rate,
            adaptive_steps: u32::from(t.adaptive_steps),
            seed: self.seed as i32,
            most_alive: e.physical_max_particles,
            origin: [
                metres(e.emitter_position_x),
                -metres(e.emitter_position_y),
                -metres(e.emitter_position_z),
            ],
            target: [metres(e.target_x), -metres(e.target_y), -metres(e.target_z)],
            homing_turns: e.converge_orbit_turns,
            homing_orbit_start: e.converge_orbit_start / 100.0,
            homing_orbit_jitter: e.converge_orbit_jitter,
            homing_wander: metres(e.converge_orbit_turbulence),
            homing_sheets: e.converge_sheets,
            homing_sheet_size: metres(e.converge_sheet_size),
            fan_depth: e.speed_fans,
            fan_count: e.speed_fan_count,
            ragged: e.ragged_emission,
            ragged_size: metres(e.ragged_size),
            ragged_lines: u32::from(e.ragged_lines),
            ragged_drift: e.ragged_drift,
            orbit_rate: e.emitter_orbit_speed,
            grain_mm: p.grain_diameter,
            grain_power: p.grain_size_power,
            grain_density: p.grain_density,
            specific_heat: p.specific_heat,
            emissivity: p.glow_emissivity,
            kelvin_jitter: p.temperature_jitter,
            burn_secs: p.burn_length,
            burn_jitter: p.burn_jitter,
            burn_out_kelvin: p.burn_out,
            split_chance: p.split_chance,
            split_count: p.split_branches,
            split_heat: p.split_heat,
            split_generations: p.split_generations,
            grain_trail_rate: p.trail_grain_rate,
            grain_trail_size: p.trail_grain_size,
            grain_trail_carry: p.trail_grain_inherit,
            grain_trail_burn: p.trail_grain_burn,
            grain_trail_life: p.trail_grain_life,
            feather: if p.particle_edge == 2 {
                share(p.particle_feather)
            } else {
                0.0
            },
            ragged_fade: p.ragged_fade,
            ragged_fade_size: metres(p.ragged_fade_size),
            ragged_fade_from: p.ragged_fade_start / 100.0,
            settle_secs: m.calm_after,
            start_agitation: m.early_stir,
            start_flash: m.early_flash,
            glint: c.tumble_flash,
            glint_rate: c.tumble_rate,
            twinkle_rate: c.twinkle_rate,
            twinkle_share: c.lit_share / 100.0,
            ramp_fade: u32::from(c.own_fade),
            lit_direction: [c.light_x, -c.light_y, -c.light_z],
            box_feather: e.box_soft,
            gusts: m.gusts / 100.0,
            gust_rate: m.gust_rate,
            churn_roughness: m.turbulence_roughness,
            churn_vertical: m.turbulence_vertical,
            floor_height: -metres(f.floor_height),
            contact_cooling: f.cool_on_contact,
            atmos_shared: u32::from(a.atmosphere_shared),
            atmos_solve: a.atmosphere_solve,
            atmos_step_rate: a.atmosphere_step_rate,
            atmos_forces: a.atmosphere_forces,
            atmos_obstacles: a.atmosphere_obstacles,
            show_flow: a.show_flow as i32,
            flow_length: a.flow_length,
            flow_lines: a.flow_lines / 100.0,
            forward_scatter: l.forward_scatter,
            grey_variation: l.grey_spread,
            lit_tint: rgb(l.lamp_tint),
            self_shadowing: l.self_shadowing,
            flake_sheen: l.sheen,
            flake_sheen_focus: l.sheen_focus,
            beam_width: metres(l.beam_width),
            beam_edge: l.beam_edge,
            beam_streaks: l.beam_streaks,
            beam_lamp: metres(l.beam_lamp),
            beam_at: [
                metres(l.beam_offset_x),
                -metres(l.beam_offset_y),
                -metres(l.beam_offset_z),
            ],
            floor_glow: l.floor_glow,
            floor_albedo: l.floor_albedo,
            floor_glow_size: metres(l.floor_glow_size),
            floor_glow_softness: metres(l.floor_glow_softness),
            floor_glow_smoothing: l.floor_glow_smoothing,
            layer_glow: l.layer_glow,
            drawn_as: u32::from(fl.particle_shape == FLAKES),
            flake: fl.flake,
            flake_spin: fl.flake_spin,
            flake_flutter: fl.flake_flutter,
            flake_tumble: fl.flake_tumble,
            flake_glide: metres(fl.flake_glide),
            flake_flight: fl.flight,
            flake_weight: fl.flake_weight,
            flake_turn: fl.flake_orientation,
            circle_lift: sh.circle_lift,
            circle_bright_points: sh.bright_points as f32,
            circle_bright_width: sh.bright_point_width,
            ball_along_surface: sh.launch_along_surface,
            ball_dome: u32::from(sh.dome),
            ball_dome_rise: sh.dome_rise_time,
            ball_grow: sh.grow_time,
            layer_reads: y.layer_reads,
            layer_contrast: y.emit_contrast,
            layer_threshold: y.emit_threshold,
            layer_colour: y.layer_colour,
            layer_shown: y.show_layer,
            wear_softness: y.wear_softness,
            sweep_from: y.sweep_from as i32,
            sweep_width: y.sweep_width,
            shutter_offset: t.shutter_offset,
            blur_quality: t.blur_quality,
            iris_blades: lens.disc_blades,
            iris_rotation: lens.disc_rotation,
            iris_roundness: lens.disc_roundness / 100.0,
            iris_squeeze: lens.disc_squeeze,
            iris_cat_eye: lens.disc_cat_eye / 100.0,
            iris_rim: lens.disc_rim / 100.0,
            iris_rings: lens.disc_rings / 100.0,
            iris_fringe: lens.disc_fringe / 100.0,
            iris_swirl: lens.disc_swirl / 100.0,
            flock: [
                if flocks {
                    metres(m.physical_flock_radius).max(0.0)
                } else {
                    0.0
                },
                ways[0],
                ways[1],
                ways[2],
            ],
            ..Settings::default()
        };

        let panel = Panel {
            scale,
            amount: o.overall_amount,
            launch_speed: o.overall_launch_speed,
            life_scale: o.overall_life,
            spread_scale: o.overall_spread,
            particle_size: o.overall_particle_size,
            colours: o.overall_colours,
            hue: o.overall_hue,
            heat_shift: o.overall_heat,
            brightness_shift: o.overall_brightness,
            material: p.material,
            rate: e.physical_rate,
            start: e.begin_at,
            duration: e.duration,
            shape: e.emitter_shape,
            emitter_size: e.emitter_size * k,
            box_size: [e.box_width, e.box_height, e.box_depth],
            circle_spin: sh.circle_spin,
            circle_push: sh.circle_push,
            opening_time: sh.opening_time,
            opening_turns: sh.opening_turns,
            shot_time: sh.shot_time,
            shot_wobble: sh.shot_wobble * k,
            shot_launch_burst: sh.launch_burst,
            shot_impact_burst: sh.impact_burst,
            shot_burst_speed: sh.shot_burst_speed * k,
            direction: e.emitter_direction,
            tilt: e.emitter_tilt,
            spread: e.launch_spread,
            fan_thickness: e.fan_depth,
            speed: e.particle_speed * k,
            speed_jitter: e.particle_speed_jitter,
            inherit: e.inherit_motion,
            converge: e.converge_on,
            converge_distance: e.converge_distance * k,
            converge_spiral: e.converge_spiral,
            emitter_speed: [e.emitter_speed_x, e.emitter_speed_y, e.emitter_speed_z].map(|v| v * k),
            orbit_radius: e.emitter_orbit_radius * k,
            life: p.particle_life,
            life_jitter: p.particle_life_jitter,
            size: p.particle_size * k,
            size_jitter: p.particle_size_jitter,
            size_at_birth: p.size_at_birth,
            size_at_death: p.size_at_death,
            fade_in: p.fade_in_time,
            fade_out: p.fade_out_time,
            soft_edge: p.particle_edge == 1,
            ribbon_length: p.ribbon_length as f32,
            ribbon_brightness: p.ribbon_brightness,
            ribbon_breadth: p.ribbon_breadth,
            ribbon_narrowing: p.ribbon_narrowing,
            grain_trail_speed: p.trail_grain_speed * k,
            branch_speed: p.branch_speed * k,
            ramp: [
                c.birth_colour,
                c.second_colour,
                c.third_colour,
                c.death_colour,
            ]
            .map(rgb),
            ramp_at: [c.second_colour_at, c.third_colour_at],
            heat: c.temperature,
            burning_offset: c.burning_offset,
            cooling: c.cool_rate,
            flame_tint: rgb(c.flame_tint),
            tint_amount: c.tint_amount,
            brightness: c.brightness,
            white_core: c.hot_centre,
            twinkle: c.twinkle,
            speed_tint_amount: c.speed_tint_amount,
            slow_colour: rgb(c.slow_colour),
            fast_colour: rgb(c.fast_colour),
            speed_brightness: c.speed_brightness,
            slow_speed: c.slow_speed * k,
            fast_speed: c.fast_speed * k,
            weight: m.weight,
            gravity: m.motion_gravity,
            wind_speed: m.breeze_speed * k,
            wind_direction: m.breeze_direction,
            wind_tilt: m.breeze_tilt,
            turbulence: m.turbulence * k,
            turbulence_size: m.turbulence_size * k,
            turbulence_evolve: m.turbulence_evolve,
            turbulence_detail: m.turbulence_detail as f32,
            turbulence_curl: m.turbulence_curl,
            turbulence_ramp: m.turbulence_ramp,
            rise_speed: m.rising_air * k,
            updraft_width: m.rising_air_width * k,
            emitter_swirl: m.swirl_round_emitter * k,
            time_speed: t.simulation_speed,
            real_time_blur: t.real_time_blur,
            warm_up: e.warm_up,
            forces: PanelForce::gather(
                &self.physical_motion.beside(self.inline_force(px_scale), k),
                placed,
            ),
            events: [
                PanelEvent {
                    kind: v.event,
                    age: v.event_age,
                    count: v.event_particles,
                    speed: v.event_speed * k,
                    inherit: v.event_inherit,
                    size: v.event_size,
                    heat: v.event_heat,
                    life: v.event_life,
                },
                PanelEvent {
                    kind: v.event_2,
                    age: v.event_2_age,
                    count: v.event_2_particles,
                    speed: v.event_2_speed * k,
                    inherit: v.event_2_inherit,
                    size: v.event_2_size,
                    heat: v.event_2_heat,
                    life: v.event_2_life,
                },
            ],
            stir: a.atmosphere_stir,
            swirl_size: a.atmosphere_swirl_size,
            lift: a.atmosphere_lift,
            calm: a.atmosphere_calm,
            coupling: a.atmosphere_coupling,
            simulated: a.atmosphere_model == 1,
            fit_box: a.atmosphere_fit,
            cells: detail_cells(a.atmosphere_detail, a.atmosphere_cells),
            air_box: [a.atmosphere_width, a.atmosphere_height, a.atmosphere_depth].map(|v| v * k),
            atmos_shift: [
                a.atmosphere_offset_x,
                a.atmosphere_offset_y,
                a.atmosphere_offset_z,
            ]
            .map(|v| v * k),
            box_follows: a.atmosphere_follow,
            blast: a.atmosphere_blast * k,
            blast_radius: a.atmosphere_blast_radius * k,
            blast_time: a.atmosphere_blast_time,
            heat_source: a.atmosphere_heat_source,
            heat_source_size: a.atmosphere_heat_source_size * k,
            rise_strength: a.atmosphere_buoyancy,
            heat_with_emitter: a.atmosphere_heat_rises == 1,
            swirls: a.atmosphere_swirl,
            stirring: a.atmosphere_churn * k,
            stirring_size: a.atmosphere_churn_size * k,
            fine_detail: a.atmosphere_fine_detail,
            fine_detail_size: a.atmosphere_fine_detail_size * k,
            push: a.atmosphere_push,
            atmos_heat: a.atmosphere_heat,
            wake: a.atmosphere_trail,
            damping: a.atmosphere_damping,
            atmos_cooling: a.atmosphere_cooling,
            stirring_decay: a.atmosphere_churn_fade,
            heat_flicker: a.atmosphere_source_flicker,
            floor: f.floor_on,
            bounce: f.floor_bounce,
            bounce_jitter: f.floor_bounce_jitter,
            friction: f.floor_friction,
            roughness: f.floor_roughness,
            shatter: f.shatter,
            fragments: f.fragments,
            show_flow: a.show_flow,
            flow_length: a.flow_length,
            flow_lines: a.flow_lines,
            ..Panel::default()
        };
        panel.apply(&mut s);
        if s.glow_kind != crate::fx::phys::settings::HEAT {
            s.burn_secs = 0.0;
            s.split_chance = 0.0;
        }
        s.contact = crate::fx::points::Contact::from_code(f.physical_on_contact) as u32;
        if s.contact != 0 {
            s.bounciness = 0.0;
            s.scuff = 0.0;
            s.shatter = 0.0;
        }
        s.edge = crate::fx::points::Edge::from_code(m.physical_edge) as u32;
        let margin = metres(m.physical_edge_margin).max(0.0);
        s.edge_box = [-margin, -margin, margin, margin];
        s.colour_blend = crate::oklab::chosen(self.particle.colour_mixing, crate::oklab::OKLAB);
        self.physical_emitter.apply(&mut s, metres);
        self.physical_arc.apply(&mut s, metres);
        self.physical_reflect.apply(&mut s, metres);
        s
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::fx::builtins::instantiate;
    use crate::fx::markers::MarkerContext;
    use crate::fx::params::Params;
    use crate::fx::registry::EffectMetadata;
    use crate::fx::tests::{fixed, resolve_bag};

    #[test]
    fn physical_settings_do_not_follow_the_preview_size() {
        let mut e = instantiate("particulate").unwrap();
        for p in &mut e.params {
            if p.id == "particle_size" {
                p.value = fixed(1.5);
            }
        }
        let at = |px_scale: f32| {
            let bag = resolve_bag(
                std::slice::from_ref(&e),
                0.0,
                1000.0,
                px_scale,
                &MarkerContext::NONE,
            );
            let p = Params::new(&bag);
            Particulate::read(p).physical_settings(Particulate::px_scale_of(p))
        };
        let full = at(1.0);
        let half = at(0.5);
        assert_eq!(bytemuck::bytes_of(&full), bytemuck::bytes_of(&half));
        assert!(full.launch_speed > 0.0 && full.circle_radius > 0.0);
        assert!(!crate::fx::phys::emit_plan::spawns(&full, false));
        assert_eq!(
            bytemuck::bytes_of(&full)[16..40],
            bytemuck::bytes_of(&Settings::default())[16..40]
        );
    }
}
