use std::f32::consts::{PI, TAU};

use crate::Primitive;

const ROUND: u32 = 48;
const ARC: u32 = 12;

type Profile = Vec<[f32; 4]>;

fn arc(radius: f32, middle: f32, from: f32) -> Profile {
    let point = |k: u32| {
        let angle = from + PI / 2.0 * k as f32 / ARC as f32;
        let (z, r) = angle.sin_cos();
        [r.max(0.0) * radius, middle + z * radius, r.max(0.0), z]
    };
    (0..=ARC).map(point).collect()
}

pub(super) fn round(kind: &str, radius: f32, height: f32) -> Primitive {
    let (low, high) = (-height / 2.0, height / 2.0);
    let floor = vec![[0.0, low, 0.0, -1.0], [radius, low, 0.0, -1.0]];
    let profiles = match kind {
        "Sphere" => vec![arc(radius, 0.0, -PI / 2.0), arc(radius, 0.0, 0.0)],
        "Capsule" => vec![
            arc(radius, low, -PI / 2.0),
            vec![[radius, low, 1.0, 0.0], [radius, high, 1.0, 0.0]],
            arc(radius, high, 0.0),
        ],
        "Cone" => {
            let slope = radius.hypot(height).max(f32::MIN_POSITIVE);
            let (out, up) = (height / slope, radius / slope);
            vec![floor, vec![[radius, low, out, up], [0.0, high, out, up]]]
        }
        _ => vec![
            floor,
            vec![[radius, low, 1.0, 0.0], [radius, high, 1.0, 0.0]],
            vec![[radius, high, 0.0, 1.0], [0.0, high, 0.0, 1.0]],
        ],
    };
    let mut p = Primitive::default();
    for profile in profiles {
        let first = p.positions.len() as u32;
        for &[r, z, out, up] in &profile {
            for k in 0..=ROUND {
                let (sin, cos) = (TAU * k as f32 / ROUND as f32).sin_cos();
                p.positions.push([r * cos, r * sin, z]);
                p.normals.push([out * cos, out * sin, up]);
            }
        }
        for row in 0..profile.len() as u32 - 1 {
            for k in 0..ROUND {
                let a = first + row * (ROUND + 1) + k;
                let b = a + ROUND + 1;
                p.indices.extend([a, a + 1, b + 1, a, b + 1, b]);
            }
        }
    }
    p
}

pub(super) fn flat(kind: &str, wide: f32, long: f32) -> Primitive {
    let (x, y) = (wide / 2.0, long / 2.0);
    let sides: &[usize] = if kind == "Plane" {
        &[0]
    } else {
        &[0, 1, 2, 3, 4, 5]
    };
    let mut p = Primitive::default();
    for &side in sides {
        let first = p.positions.len() as u32;
        let up = if kind == "Plane" { 0.0 } else { x };
        for [u, v] in [[-x, -y], [x, -y], [x, y], [-x, y]] {
            let (at, facing) = if side < 3 {
                ([u, v, up], [0.0, 0.0, 1.0])
            } else {
                ([v, u, -up], [0.0, 0.0, -1.0])
            };
            p.positions.push(turned(at, side % 3));
            p.normals.push(turned(facing, side % 3));
        }
        p.indices.extend([0, 1, 2, 0, 2, 3].map(|k| first + k));
    }
    p
}

pub(super) fn turned([x, y, z]: [f32; 3], by: usize) -> [f32; 3] {
    [[x, y, z], [z, x, y], [y, z, x]][by]
}
