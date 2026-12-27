use super::{cache, map, shutter, CloudLayer, GpuCloud, PROTOTYPE_SCALE};
use glam::{Mat4, Vec3};

const GRIDS: [(u32, u32); 4] = [(128, 32), (256, 64), (384, 96), (512, 128)];
const WEATHER_TILES: f64 = 5.0;

fn unit_hash(seed: u32, salt: u32) -> f64 {
    let mut v = seed.wrapping_mul(747_796_405).wrapping_add(2_891_336_453)
        ^ salt.wrapping_mul(2_654_435_761);
    v = ((v >> ((v >> 28) + 4)) ^ v).wrapping_mul(277_803_737);
    v = (v >> 22) ^ v;
    f64::from(v) / 4_294_967_296.0
}

fn seed_offset(seed: u32, texels: u32, salt: u32) -> [f64; 3] {
    [0, 1, 2]
        .map(|k| (unit_hash(seed, salt * 3 + k) * f64::from(texels)).floor() / f64::from(texels))
}

fn wrapped(v: [f64; 3]) -> [f32; 4] {
    [
        v[0].rem_euclid(1.0) as f32,
        v[1].rem_euclid(1.0) as f32,
        v[2].rem_euclid(1.0) as f32,
        0.0,
    ]
}

pub(super) fn finite(v: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        fallback
    }
}

pub(super) struct Deck {
    to_deck: Mat4,
    extent: [f32; 3],
    up_world: Vec3,
}

pub(super) fn deck(c: &CloudLayer) -> Option<Deck> {
    let [ax, ay, az, corner] = c.from_box.map(Vec3::from);
    let extent = [ax.length(), ay.length(), az.length()];
    if extent.iter().any(|e| !e.is_finite() || *e <= 1e-3) {
        return None;
    }
    let ex = ax / extent[0];
    let up = -ay / extent[1];
    let ez = az / extent[2];
    let origin = corner + ay;
    let rotate = Mat4::from_cols(
        ex.extend(0.0),
        up.extend(0.0),
        ez.extend(0.0),
        glam::Vec4::W,
    )
    .transpose();
    Some(Deck {
        to_deck: rotate * Mat4::from_translation(-origin),
        extent,
        up_world: up,
    })
}

pub(super) fn gpu_cloud(c: &CloudLayer, mapped: bool) -> Option<(GpuCloud, GpuCloud, [u32; 2])> {
    let d = deck(c)?;
    let size = finite(c.cloud_size, 3000.0).max(1.0);
    let s = f64::from(size) / PROTOTYPE_SCALE;
    let sf = s as f32;
    let detail_size = finite(c.detail_size, 400.0).max(1.0);
    let weather_size = size * 8.0;
    let quality = (c.quality as usize).min(GRIDS.len() - 1);
    let (nx, ny) = GRIDS[quality];
    let opacity = finite(c.opacity, 1.0).clamp(0.0, 1.0);
    let sigma = 0.04 / sf * finite(c.density, 50.0).max(0.0) / 50.0 * opacity;
    let blown = shutter::blown(c, c.time);
    let streaks = finite(c.streaks, 0.0).clamp(0.0, 1.0);
    let stretch = 1.0 + 7.0 * f64::from(streaks) * f64::from(streaks);
    let (sin, cos) = if streaks > 0.0 {
        shutter::turn(c)
    } else {
        (0.0, 1.0)
    };
    let turned = f64::from(finite(c.evolution, 0.0)) * 0.01 * f64::from(size) / 3f64.sqrt();
    let offsets = |blown: [f64; 3], varied: bool| {
        let [bx, by, bz] = blown;
        let blown = if c.endless || streaks <= 0.0 {
            [bx / stretch, by, bz]
        } else {
            [(bx * cos + bz * sin) / stretch, by, bz * cos - bx * sin]
        };
        let looked = |scale: f64, texels: u32, salt: u32| {
            let o = seed_offset(c.seed, texels, salt);
            wrapped([0, 1, 2].map(|k| o[k] + (blown[k] + turned) / scale))
        };
        let wo = seed_offset(c.seed, 512, 3);
        let [x, y, z, _] = looked(f64::from(size), 128, 1);
        [
            [x, y, z, 1.0 + 6.0 * finite(c.hardness, 0.5).clamp(0.0, 1.0)],
            looked(f64::from(detail_size), 32, 2),
            [
                (wo[0] + 0.31 + blown[0] / f64::from(weather_size)).rem_euclid(WEATHER_TILES)
                    as f32,
                (wo[1] + 0.17 + blown[2] / f64::from(weather_size)).rem_euclid(WEATHER_TILES)
                    as f32,
                0.0,
                f32::from(u8::from(varied)),
            ],
        ]
    };
    let rounding = finite(c.rounding, 0.6).clamp(0.0, 1.0);
    let [off_shape, mut off_detail, off_weather] = offsets(blown, true);
    off_detail[3] = rounding;
    let turned_to = |v: Vec3| {
        if c.endless && streaks > 0.0 {
            let (sin, cos) = (sin as f32, cos as f32);
            Vec3::new(v.x * cos + v.z * sin, v.y, v.z * cos - v.x * sin)
        } else {
            v
        }
    };
    let to_deck = Mat4::from_cols(
        turned_to(Vec3::X).extend(0.0),
        glam::Vec4::Y,
        turned_to(Vec3::Z).extend(0.0),
        glam::Vec4::W,
    ) * d.to_deck;
    let sun_deck = match c.sun {
        Some(s) => to_deck
            .transform_vector3(Vec3::from(s.to_sun))
            .normalize_or_zero(),
        None => {
            let el = finite(c.sun_elevation, 20.0).to_radians();
            let az = finite(c.sun_direction, 20.0).to_radians();
            turned_to(Vec3::new(
                el.cos() * az.sin(),
                el.sin(),
                el.cos() * az.cos(),
            ))
        }
    };
    let sun_deck = if sun_deck == Vec3::ZERO {
        Vec3::Y
    } else {
        sun_deck
    };
    let sun_col = match c.sun {
        Some(s) => s
            .colour
            .map(|v| finite(v, 0.0).max(0.0) * std::f32::consts::PI),
        None => [std::f32::consts::PI; 3],
    };
    let sun_col = [0, 1, 2].map(|k| sun_col[k] * finite(c.sun_colour[k], 1.0).max(0.0));
    let sky_light = finite(c.sky_light, 100.0).max(0.0) / 100.0;
    let fade = finite(c.fade_distance, 0.0).max(0.0);
    let reach = if fade > 0.0 { fade } else { 64.0 * size };
    let [x, h, z] = d.extent;
    let (span, lo) = if c.endless {
        let across = f64::from(size) * 8.0;
        let at = |b: f64, across: f64| (-b).rem_euclid(across) as f32;
        (
            [(across * stretch) as f32, h, across as f32],
            [at(blown[0], across * stretch), 0.0, at(blown[2], across)],
        )
    } else {
        ([x, h, z], [0.0; 3])
    };
    let coverage = finite(c.coverage, 0.5).clamp(0.0, 1.0);
    let rows = to_deck.transpose().to_cols_array_2d();
    let part = |v: f32| finite(v, 0.0).clamp(0.0, 1.0);
    let mut cloud = GpuCloud {
        to_deck: [rows[0], rows[1], rows[2]],
        extent: [x, h, z, f32::from(u8::from(c.endless))],
        scale: [
            size,
            detail_size,
            weather_size,
            coverage + (0.35 + 0.3 * rounding) * coverage * (1.0 - coverage),
        ],
        shape: [
            finite(c.towering, 0.5).clamp(0.0, 1.0),
            finite(c.billows, 0.6).clamp(0.0, 1.0),
            finite(c.detail, 0.35).clamp(0.0, 1.0),
            sigma,
        ],
        off_shape,
        off_detail,
        off_weather,
        sun: [
            sun_deck.x,
            sun_deck.y,
            sun_deck.z,
            finite(c.silver_lining, 50.0).clamp(0.0, 100.0) / 50.0,
        ],
        sun_col: [
            sun_col[0],
            sun_col[1],
            sun_col[2],
            finite(c.softness, 100.0).clamp(0.0, 100.0) / 100.0,
        ],
        sky: [
            c.sky_colour[0].max(0.0) * sky_light,
            c.sky_colour[1].max(0.0) * sky_light,
            c.sky_colour[2].max(0.0) * sky_light,
            sky_light,
        ],
        up: [d.up_world.x, d.up_world.y, d.up_world.z, fade],
        light: [12.0 * sf, 6.0 * sf, reach, 0.0],
        grid_lo: [lo[0], lo[1], lo[2], ny as f32],
        grid_size: [span[0], span[1], span[2], nx as f32],
        cache_lo: [lo[0], lo[1], lo[2], cache::CELLS[1] as f32],
        cache_size: [span[0], span[1], span[2], 0.0],
        form: [
            part(c.variety),
            part(c.anvil),
            part(c.soft_base),
            part(c.wisps),
        ],
        lay: [cos as f32, sin as f32, (1.0 / stretch) as f32, streaks],
        look: [
            part(c.contrast),
            part(c.patchiness),
            part(c.ripples),
            part(c.fine_detail),
        ],
    };
    let mut bake = cloud;
    if mapped {
        cloud.off_weather[2] = 1.0;
        bake.off_weather[2] = f32::from(u8::from(!c.endless));
    }
    if c.endless {
        [bake.off_shape, bake.off_detail, bake.off_weather] = offsets([0.0; 3], false);
        bake.off_detail[3] = rounding;
        bake.grid_lo = [0.0, 0.0, 0.0, ny as f32];
        bake.cache_lo = [0.0, 0.0, 0.0, cache::CELLS[1] as f32];
    }
    bake.light[2] = 64.0 * size;
    bake.cache_size[3] = cache::CELLS[0] as f32;
    Some((cloud, bake, [nx, ny]))
}

pub(super) fn bake_key(cloud: &GpuCloud, map: Option<&map::CloudMap>) -> Vec<u8> {
    let mut masked = *cloud;
    masked.sun[3] = 0.0;
    masked.sun_col = [0.0; 4];
    masked.sky = [0.0; 4];
    masked.up = [0.0; 4];
    masked.light[2] = 0.0;
    masked.light[3] = 0.0;
    masked.look[0] = 0.0;
    masked.look[3] = 0.0;
    let mut key = bytemuck::bytes_of(&masked).to_vec();
    if let Some(map) = map {
        key.extend(map.name.to_le_bytes());
    }
    key
}
