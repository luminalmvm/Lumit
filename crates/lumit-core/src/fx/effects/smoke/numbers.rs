use super::{Grid, Smoke};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Physics {
    pub steps: u32,
    pub speed: f32,
    pub stirred: f32,
    pub emit_kind: u32,
    pub wind: [f32; 4],
    pub emit: [f32; 3],
    pub middle: [f32; 4],
    pub reach: [f32; 4],
    pub jet: [f32; 4],
    pub motion: [f32; 4],
    pub turb: [f32; 4],
    pub burn: [f32; 4],
    pub fade: [f32; 4],
    pub more: [f32; 4],
    pub source_carry: f32,
    pub ember_rate: f64,
    pub ember_life: f32,
    pub sparks: [f32; 3],
    pub seed: [f32; 4],
}

const SHORTEST_LIFE: f64 = 0.3;
const LONGEST_LIFE: f64 = 1.2;
const LIFE_STIRRED: f64 = 0.75;
const LIFE_GROWS: f64 = 0.12;
const LAUNCH_PULL: f32 = 12.0;
const SKIN_CELLS: f32 = 1.5;
const EMBER_THROW: f32 = 0.35;
const EMBER_SWAY: f32 = 0.55;
const EMBER_FALL: f32 = 0.03;
const MOST_EMBERS: f32 = 5000.0;
const MOST_PATCH: f32 = 0.35;

fn real(v: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        0.0
    }
}

fn share(v: f32) -> f32 {
    real(v).max(0.0) / 100.0
}

#[must_use]
pub fn air_cells(g: &Grid) -> [u32; 3] {
    g.cells.map(|c| c / 2)
}

#[must_use]
pub fn physics(rows: &Smoke, g: &Grid) -> Physics {
    let [nx, ny, nz] = air_cells(g).map(|c| c as f32);
    let longest = nx.max(ny).max(nz);
    let per_px = 0.5 / g.cell_px.max(1e-3);
    let across = share(rows.emit_size).min(1.0) * nx.min(nz) * 0.5;
    let high = (across * 0.55).min(ny * 0.09).max(1.2);
    let raised = share(rows.emit_height).min(1.0) * (ny - high * 2.0).max(0.0);
    let (sin, cos) = real(rows.launch_angle).to_radians().sin_cos();
    let launch = real(rows.launch_speed) * per_px;
    let flame = share(rows.flame_length).max(0.05);
    let fades = share(rows.dissipation);
    let widest = if rows.emit_from == 0 {
        let never_out = 1.0 + 10.0 * (0.75 - share(rows.breakup)).max(0.0);
        MOST_PATCH * 200.0 * across / longest * never_out
    } else {
        f32::INFINITY
    };
    let patches = real(rows.breakup_size).min(widest);
    let seed = |k: i64| ((i64::from(rows.seed.max(0)) * k) % 1024) as f32 / 1024.0;
    let motion = [
        (real(rows.buoyancy) / 100.0).clamp(-4.0, 16.0) * 7.0,
        (real(rows.smoke_weight) / 100.0).clamp(-4.0, 16.0) * 0.6,
        share(rows.vorticity).min(4.0) * 0.16,
    ];
    let emit = [
        share(rows.density) * 3.0,
        share(rows.temperature) * 0.9,
        share(rows.fuel),
    ];
    let turbulence = share(rows.turbulence).min(4.0) * 6.2;
    let pushed = motion[0].abs() * (emit[1] + emit[2]) + motion[1].abs() * emit[0] + turbulence;
    Physics {
        stirred: pushed.sqrt() + launch.abs() / longest,
        steps: rows.sub_steps.clamp(1, 8) as u32,
        speed: share(rows.speed).min(10.0),
        emit_kind: rows.emit_from.min(2),
        wind: [
            real(rows.wind_across) * per_px,
            real(rows.wind_vertical) * per_px,
            real(rows.wind_depth) * per_px,
            1.0,
        ],
        emit,
        middle: [
            nx * 0.5,
            ny - high * 0.55 - 1.0 - raised,
            nz * 0.5,
            rows.emit_shape.min(2) as f32,
        ],
        reach: [
            across.max(1e-3),
            high,
            across.max(1e-3),
            0.3 * longest * share(rows.breakup).max(0.15),
        ],
        jet: [
            launch * sin,
            -launch * cos,
            0.0,
            if launch == 0.0 { 0.0 } else { LAUNCH_PULL },
        ],
        motion: [
            motion[0] * longest,
            motion[1] * longest,
            motion[2] * longest,
            SKIN_CELLS,
        ],
        turb: [
            turbulence * longest,
            25.0 / real(rows.turbulence_size).max(1.0),
            share(rows.swirls).min(4.0) * 1.2,
            share(rows.turbulence_speed),
        ],
        burn: [
            2.5 * share(rows.burn_speed),
            1.5,
            share(rows.soot),
            share(rows.expansion),
        ],
        fade: [0.18, 0.8 / flame, 4.5 / flame, 3.0 * fades * fades + 0.02],
        more: [
            0.02,
            share(rows.breakup).min(1.0),
            25.0 / patches.max(0.5),
            3.0,
        ],
        source_carry: share(rows.source_speed),
        ember_rate: f64::from(real(rows.embers).clamp(0.0, MOST_EMBERS)),
        ember_life: real(rows.ember_life).max(0.05),
        sparks: [
            EMBER_THROW * longest,
            EMBER_SWAY * share(rows.ember_flutter) * longest,
            EMBER_FALL * longest,
        ],
        seed: [
            seed(311),
            seed(577),
            seed(809),
            share(rows.gusts) * 100.0 * per_px,
        ],
    }
}

#[must_use]
pub fn detail_life(was: f64, fed: bool, p: &Physics, span: f64) -> f64 {
    let stirred =
        (LIFE_STIRRED / f64::from(p.stirred).max(1e-3)).clamp(SHORTEST_LIFE, LONGEST_LIFE);
    let most = if fed { stirred } else { LONGEST_LIFE };
    if was > 0.0 {
        (was + span * LIFE_GROWS).min(most)
    } else if fed {
        stirred
    } else {
        SHORTEST_LIFE
    }
}

#[must_use]
pub fn starts_again(from: f64, to: f64) -> [bool; 2] {
    let crosses = |at: f64| (to - at).floor() > (from - at).floor();
    [from <= 0.0 || crosses(0.0), crosses(0.5)]
}

#[must_use]
pub fn embers_born(rate: f64, from: f64, to: f64) -> u32 {
    ((to * rate).floor() - (from * rate).floor()).max(0.0) as u32
}

#[must_use]
pub fn warm_frames(rows: &Smoke, frame_seconds: f64) -> i64 {
    let seconds = f64::from(real(rows.pre_run)).clamp(0.0, 30.0);
    (seconds / frame_seconds.max(1e-4)).round() as i64
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub thickness: f32,
    pub smoke: [f32; 3],
    pub shadow: f32,
    pub detail: f32,
    pub detail_cells: f32,
    pub forward: f32,
    pub bleed: f32,
    pub fill: f32,
    pub fire_low: [f32; 3],
    pub fire_high: [f32; 3],
    pub fire_gain: f32,
    pub fire_start: f32,
    pub fire_contrast: f32,
    pub fire_opacity: f32,
    pub white_hot: f32,
    pub fire_light: f32,
    pub base: [f32; 3],
    pub base_gain: f32,
    pub ember_size: f32,
    pub ember_gain: f32,
}

const THICK_ACROSS: f32 = 50.0;
const FLAME_ACROSS: f32 = 1200.0;
const BASE_ACROSS: f32 = 40.0;
const FIRE_LIGHT: f32 = 0.0044;
const DETAIL_CELLS: f32 = 26.0;
const EMBER_GAIN: f32 = 9.0;

#[must_use]
pub fn look(rows: &Smoke, longest: f32, opacity: f32) -> Look {
    let rgb = |c: [f32; 4]| [c[0], c[1], c[2]].map(|v| real(v).max(0.0));
    let per = 1.0 / longest.max(1.0);
    let opacity = real(opacity).clamp(0.0, 1.0);
    Look {
        thickness: THICK_ACROSS * share(rows.thickness) * per * opacity,
        smoke: rgb(rows.smoke_colour),
        shadow: share(rows.shadow_strength).min(1.0),
        detail: share(rows.detail).min(4.0),
        detail_cells: DETAIL_CELLS * share(rows.detail_size).max(0.05),
        forward: (real(rows.forward_scatter) / 100.0).clamp(-0.9, 0.9),
        bleed: share(rows.light_bleed).min(1.0),
        fill: share(rows.fill_light),
        fire_low: rgb(rows.fire_colour),
        fire_high: rgb(rows.fire_core),
        fire_gain: FLAME_ACROSS * share(rows.fire_brightness) * per,
        fire_start: share(rows.flame_start),
        fire_contrast: 3.0 * share(rows.flame_contrast).clamp(0.1, 4.0),
        fire_opacity: opacity,
        white_hot: share(rows.white_hot).min(1.0),
        fire_light: FIRE_LIGHT * share(rows.fire_light) * longest,
        base: rgb(rows.base_colour),
        base_gain: BASE_ACROSS * share(rows.base_glow) * per,
        ember_size: real(rows.ember_size).max(0.0),
        ember_gain: EMBER_GAIN * share(rows.ember_brightness),
    }
}
