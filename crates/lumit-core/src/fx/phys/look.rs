use super::prepared::Prepared;
use super::settings::Settings;
use bytemuck::{Pod, Zeroable};

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct Look {
    pub mode: u32,
    pub gradient: u32,
    pub fade: u32,
    pub seed: u32,
    pub emissivity: f32,
    pub tint_mix: f32,
    pub twinkle: f32,
    pub twinkle_rate: f32,
    pub twinkle_share: f32,
    pub lum: f32,
    pub core: f32,
    pub slow_speed: f32,
    pub fast_speed: f32,
    pub speed_brightness: f32,
    pub speed_tint_amount: f32,
    pub size_start: f32,
    pub size_end: f32,
    pub fade_in: f32,
    pub fade_out: f32,
    pub glint: f32,
    pub glint_rate: f32,
    pub start_flash: f32,
    pub settle_secs: f32,
    pub ragged_fade: f32,
    pub ragged_fade_size: f32,
    pub ragged_fade_from: f32,
    pub layer_mix: f32,
    pub start: f32,
    pub albedo_luma: f32,
    pub life: f32,
    pub life_jitter: f32,
    pub grow: f32,
    pub tint: [f32; 4],
    pub birth: [f32; 4],
    pub death: [f32; 4],
    pub slow: [f32; 4],
    pub fast: [f32; 4],
    pub ramp: [[f32; 4]; 4],
    pub ramp_at: [f32; 4],
    pub lit_albedo: [f32; 4],
    pub sun: [f32; 4],
    pub flake: [u32; 4],
    pub plate: [f32; 4],
    pub sheen: [f32; 4],
    pub up: [f32; 4],
    pub ribbon: [f32; 4],
    pub blend: [u32; 4],
    pub sprite: [f32; 4],
    pub cells: [u32; 4],
    pub fit: [f32; 4],
    pub over_life: [u32; 4],
    pub speeds: [f32; 4],
    pub kid_life: [f32; 4],
}

const _: () = assert!(size_of::<Look>().is_multiple_of(16));

fn four(v: [f32; 3]) -> [f32; 4] {
    [v[0], v[1], v[2], 0.0]
}

impl Look {
    #[must_use]
    pub fn new(s: &Settings, d: &Prepared) -> Self {
        let a = s.lit_albedo;
        Self {
            mode: s.glow_kind,
            gradient: d.ramp_stops,
            fade: s.ramp_fade,
            seed: s.seed as u32,
            emissivity: s.emissivity,
            tint_mix: s.flame_tint_amount,
            twinkle: s.twinkle,
            twinkle_rate: s.twinkle_rate,
            twinkle_share: s.twinkle_share,
            lum: s.ramp_brightness,
            core: s.white_core,
            slow_speed: s.slow_speed,
            fast_speed: s.fast_speed,
            speed_brightness: s.speed_brightness,
            speed_tint_amount: s.speed_tint_amount,
            size_start: s.size_at_birth,
            size_end: s.size_at_death,
            fade_in: s.fade_in_secs,
            fade_out: s.fade_out_secs,
            glint: s.glint,
            glint_rate: s.glint_rate,
            start_flash: s.start_flash,
            settle_secs: s.settle_secs,
            ragged_fade: s.ragged_fade,
            ragged_fade_size: s.ragged_fade_size,
            ragged_fade_from: s.ragged_fade_from,
            layer_mix: s.layer_colour,
            start: d.emit_on,
            albedo_luma: a[2] * 0.0722 + (a[0] * 0.2126 + a[1] * 0.7152),
            life: s.life,
            life_jitter: s.life_jitter,
            grow: if s.shape == 3 { s.ball_grow } else { 0.0 },
            tint: d.tint,
            birth: d.ramp_start,
            death: d.ramp_end,
            slow: four(s.slow_colour),
            fast: four(s.fast_colour),
            ramp: d.ramp,
            ramp_at: d.ramp_at,
            lit_albedo: [a[0], a[1], a[2], s.forward_scatter],
            sun: [
                d.lit_direction[0],
                d.lit_direction[1],
                d.lit_direction[2],
                d.lux_over_pi,
            ],
            flake: [u32::from(s.drawn_as != 0), s.flake_turn, s.flake_flight, 0],
            plate: [
                s.flake_spin,
                s.flake_flutter,
                s.flake_tumble,
                s.grey_variation,
            ],
            sheen: [s.flake_sheen, s.flake_sheen_focus, 0.0, 0.0],
            up: d.up,
            ribbon: [
                0.0,
                s.ribbon_brightness,
                s.ribbon_breadth,
                s.ribbon_narrowing,
            ],
            blend: [s.colour_blend, 0, 0, 0],
            sprite: [0.0; 4],
            cells: [0; 4],
            fit: [0.0; 4],
            over_life: [0; 4],
            speeds: [0.0; 4],
            kid_life: [s.event_life, s.event2_life, s.grain_trail_life, 0.0],
        }
    }

    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        bytemuck::bytes_of(self)
    }
}
