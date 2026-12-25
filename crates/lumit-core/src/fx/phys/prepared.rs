use super::palette::luma;
use super::settings::Settings;
use bytemuck::{Pod, Zeroable};

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct Prepared {
    pub force_count: u32,
    pub ramp_stops: u32,
    pub seed_hash: u32,
    pub pad: u32,
    pub kind: [u32; 8],
    pub pos: [[f32; 4]; 8],
    pub axis: [[f32; 4]; 8],
    pub power: [f32; 8],
    pub reach: [f32; 8],
    pub half_span: [f32; 8],
    pub fade_start: [f32; 8],
    pub fade_inv: [f32; 8],
    pub hold_rate: [f32; 8],
    pub jitter: [f32; 8],
    pub centre: [f32; 8],
    pub first: [f32; 8],
    pub second: [f32; 8],
    pub box_extent: [f32; 4],
    pub up: [f32; 4],
    pub gravity: [f32; 4],
    pub wind: [f32; 4],
    pub tint: [f32; 4],
    pub lit_direction: [f32; 4],
    pub ramp_start: [f32; 4],
    pub ramp_end: [f32; 4],
    pub eye: [f32; 4],
    pub cam_right: [f32; 4],
    pub cam_up: [f32; 4],
    pub cam_forward: [f32; 4],
    pub ramp: [[f32; 4]; 4],
    pub ramp_at: [f32; 4],
    pub gravity_len: f32,
    pub diameter: f32,
    pub base_step: f32,
    pub lux_over_pi: f32,
    pub tan_half_x: f32,
    pub tan_half_y: f32,
    pub emit_on: f32,
    pub pad2: f32,
}

const _: () = assert!(size_of::<Prepared>().is_multiple_of(16));

fn four(v: [f32; 3]) -> [f32; 4] {
    [v[0], v[1], v[2], 0.0]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[1] * b[1] + a[0] * b[0] + a[2] * b[2]
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn unit_or(v: [f32; 3], or: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len <= 0.0 {
        or
    } else {
        let inv = 1.0 / len;
        v.map(|c| c * inv)
    }
}

fn clamp01(v: f32) -> f32 {
    let v = if 0.0 < v { v } else { 0.0 };
    if 1.0 <= v {
        1.0
    } else {
        v
    }
}

fn per_luma(c: [f32; 3], floor: f32) -> Option<[f32; 3]> {
    let l = luma(c);
    if l <= floor {
        None
    } else {
        let inv = 1.0 / l;
        Some(c.map(|v| v * inv))
    }
}

fn peak_over_luma(c: [f32; 3]) -> [f32; 3] {
    let l = luma(c);
    if l <= 1e-8 {
        return [0.0; 3];
    }
    let peak = c[0].max(c[1]).max(c[2]);
    let k = peak / l;
    c.map(|v| v * k)
}

pub struct View {
    pub pos: [f32; 3],
    pub right: [f32; 3],
    pub up: [f32; 3],
    pub forward: [f32; 3],
    pub focal_px: f32,
}

fn across(f: [f32; 3]) -> [[f32; 3]; 2] {
    let u0 = if 0.999 < f[1].abs() {
        [0.0, 0.0, -1.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let r = unit_or(cross(f, u0), [0.0; 3]);
    [r, cross(r, f)]
}

#[must_use]
pub fn view(s: &Settings, width: i32) -> View {
    let mut f = unit_or(sub(s.look_at, s.eye), [0.0; 3]);
    if dot(f, f).sqrt() == 0.0 {
        f = [0.0, 0.0, -1.0];
    }
    let [r, u] = across(f);
    let roll = (s.eye_roll * std::f32::consts::PI) / 180.0;
    let (sin, cos) = roll.sin_cos();
    View {
        pos: s.eye,
        right: [0, 1, 2].map(|i| sin * u[i] + cos * r[i]),
        up: [0, 1, 2].map(|i| cos * u[i] - sin * r[i]),
        forward: f,
        focal_px: (s.lens_mm / s.film_mm) * width as f32,
    }
}

impl Settings {
    pub fn see_through(&mut self, v: &View, size: [i32; 2]) {
        let [r, u] = across(v.forward);
        self.eye = v.pos;
        self.look_at = [0, 1, 2].map(|i| v.pos[i] + v.forward[i]);
        self.eye_roll = dot(v.right, u).atan2(dot(v.right, r)).to_degrees();
        [self.frame_width, self.frame_height] = size.map(|n| n.max(1));
        self.film_mm = crate::camera::FILM_MM as f32;
        self.lens_mm = v.focal_px / self.frame_width as f32 * self.film_mm;
    }
}

#[must_use]
pub fn seed_hash(seed: i32) -> u32 {
    let x = (seed as u32)
        .wrapping_mul(747_796_405)
        .wrapping_add(4_022_213_784);
    let w = ((x >> ((x >> 28) + 4)) ^ x).wrapping_mul(277_803_737);
    (w >> 22) ^ w
}

impl Prepared {
    #[must_use]
    pub fn new(s: &Settings) -> Self {
        let mut d = Self::zeroed();
        for (i, (slot, shape)) in s.force_slots.iter().zip(s.force_forms.iter()).enumerate() {
            let r = if 0.001 <= slot.reach {
                slot.reach
            } else {
                0.001
            };
            let feather = clamp01(shape.fade);
            let grip = clamp01(shape.hold);
            let (p1, p2) = match slot.what {
                1 | 2 => (
                    slot.power * slot.power / r * (1.0 - grip),
                    (grip + grip).min(1.0),
                ),
                3 => (shape.first, shape.second),
                4 if shape.first <= 0.0 => (3.0 / r, 0.0),
                4 => (1.0 / (shape.first.min(10.0) * r), 0.0),
                5 => (shape.first, 0.0),
                _ => (0.0, 0.0),
            };
            let core = (if 0.02 < shape.centre {
                shape.centre
            } else {
                0.02
            })
            .min(1.0)
                * r;
            if slot.what != 0 {
                d.force_count = i as u32 + 1;
            }
            let put = |a: &mut [f32; 8], v: f32| {
                if let Some(x) = a.get_mut(i) {
                    *x = v;
                }
            };
            if let Some(k) = d.kind.get_mut(i) {
                *k = slot.what;
            }
            if let Some(p) = d.pos.get_mut(i) {
                *p = four(slot.at);
            }
            if let Some(a) = d.axis.get_mut(i) {
                *a = four(unit_or(slot.towards, [0.0, 1.0, 0.0]));
            }
            put(&mut d.power, slot.power);
            put(&mut d.reach, r);
            put(&mut d.half_span, shape.span.max(0.0) * 0.5);
            put(&mut d.fade_start, 1.0 - feather);
            put(&mut d.fade_inv, 1.0 / feather.max(0.001));
            put(&mut d.hold_rate, grip * 30.0 * grip);
            put(&mut d.jitter, shape.jitter.max(0.0));
            put(&mut d.centre, core.max(0.0001));
            put(&mut d.first, p1);
            put(&mut d.second, p2);
        }

        let start = per_luma(s.ramp_birth, 1e-6).unwrap_or([1.0; 3]);
        d.ramp_start = four(start);
        d.ramp_end = four(per_luma(s.ramp_death, 1e-6).unwrap_or(start));
        d.ramp_stops = s.ramp_stops;
        let ramp = [s.ramp_birth, s.ramp_second, s.ramp_third, s.ramp_death];
        d.ramp = ramp.map(|c| four(peak_over_luma(c)));
        let p2 = clamp01(s.ramp_second_at);
        let p3 = (if p2 < s.ramp_third_at {
            s.ramp_third_at
        } else {
            p2
        })
        .min(1.0);
        d.ramp_at = [0.0, p2, p3, 1.0];
        d.box_extent = four(s.box_extent);

        let width = s.frame_width.max(1);
        let height = s.frame_height.max(1);
        let cam = view(s, width);
        let focal = cam.focal_px.max(0.001);
        d.eye = four(cam.pos);
        d.cam_right = four(cam.right);
        d.cam_up = four(cam.up);
        d.cam_forward = four(cam.forward);
        d.tan_half_x = (width as f32 * 0.5) / focal;
        d.tan_half_y = (height as f32 * 0.5) / focal;

        d.gravity = four(s.gravity);
        d.gravity_len = dot(s.gravity, s.gravity).sqrt();
        d.up = four(if d.gravity_len <= 0.0 {
            [0.0, 1.0, 0.0]
        } else {
            let inv = 1.0 / -d.gravity_len;
            s.gravity.map(|c| c * inv)
        });
        d.wind = four(s.wind);
        d.diameter = s.grain_mm * 0.001;
        d.base_step = 1.0 / s.step_rate.clamp(60.0, 50000.0);
        d.emit_on = s.births_from.max(0.0);
        d.seed_hash = seed_hash(s.seed);
        d.tint = four(per_luma(s.flame_tint, 1e-6).unwrap_or([1.0; 3]));
        d.lit_direction = four(unit_or(s.lit_direction, [0.0; 3]));
        d.lux_over_pi = s.lit_lux / std::f32::consts::PI;
        d
    }
}
