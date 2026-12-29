use std::collections::HashMap;

use crate::{Image, ModelScene};

const EVERY_EDGE: usize = 20_000;
const FURTHEST: f32 = 64.0;

type Corner = [f32; 2];

#[must_use]
pub fn uv_lines(scene: &ModelScene, material: usize, width: u32, height: u32) -> Option<Image> {
    let triangles = triangles(scene, material);
    if triangles.is_empty() || width == 0 || height == 0 {
        return None;
    }
    let outline_only = triangles.len() > EVERY_EDGE;
    let mut edges: HashMap<[[u32; 2]; 2], (u32, Corner, Corner)> = HashMap::new();
    for t in &triangles {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            let (p, q) = (a.map(f32::to_bits), b.map(f32::to_bits));
            let key = if p <= q { [p, q] } else { [q, p] };
            edges.entry(key).or_insert((0, a, b)).0 += 1;
        }
    }
    let mut image = Image {
        width,
        height,
        rgba8: vec![0; width as usize * height as usize * 4],
    };
    for (count, a, b) in edges.into_values() {
        if !outline_only || count == 1 {
            line(&mut image, a, b);
        }
    }
    Some(image)
}

fn triangles(scene: &ModelScene, material: usize) -> Vec<[Corner; 3]> {
    let read = scene
        .materials
        .get(material)
        .and_then(|m| m.base_colour_texture);
    let second = read.is_some_and(|r| r.uv_set == 1);
    let (sin, cos, offset, scale) =
        read.and_then(|r| r.transform)
            .map_or((0.0, 1.0, [0.0; 2], [1.0; 2]), |t| {
                let (s, c) = t.rotation.sin_cos();
                (s, c, t.offset, t.scale)
            });
    let on_picture = |[u, v]: Corner| {
        let (u, v) = (u * scale[0], v * scale[1]);
        [cos * u + sin * v + offset[0], cos * v - sin * u + offset[1]]
    };
    let mut found = Vec::new();
    for p in scene.meshes.iter().flat_map(|m| &m.primitives) {
        if p.material.unwrap_or(0) != material {
            continue;
        }
        let uvs = if second { &p.uv1 } else { &p.uv0 };
        for t in p.indices.chunks_exact(3) {
            let at = |k: usize| uvs.get(t[k] as usize).copied().map(on_picture);
            let (Some(a), Some(b), Some(c)) = (at(0), at(1), at(2)) else {
                continue;
            };
            let area = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
            if !area.is_finite() || area == 0.0 {
                continue;
            }
            let tile = [0, 1].map(|k| ((a[k] + b[k] + c[k]) / 3.0).floor());
            found.push([a, b, c].map(|p| [p[0] - tile[0], p[1] - tile[1]]));
        }
    }
    found
}

fn line(image: &mut Image, a: Corner, b: Corner) {
    if [a, b].as_flattened().iter().any(|v| v.abs() > FURTHEST) {
        return;
    }
    let (w, h) = (image.width as f32, image.height as f32);
    let (from, to) = ([a[0] * w, a[1] * h], [b[0] * w, b[1] * h]);
    let steps = (to[0] - from[0])
        .abs()
        .max((to[1] - from[1]).abs())
        .ceil()
        .max(1.0) as u32;
    for i in 0..=steps {
        let f = i as f32 / steps as f32;
        let x = from[0] + (to[0] - from[0]) * f;
        let y = from[1] + (to[1] - from[1]) * f;
        if x < 0.0 || y < 0.0 || x > w || y > h {
            continue;
        }
        let x = (x as u32).min(image.width - 1) as usize;
        let y = (y as u32).min(image.height - 1) as usize;
        let at = (y * image.width as usize + x) * 4;
        if let Some(pixel) = image.rgba8.get_mut(at..at + 4) {
            pixel.copy_from_slice(&[255; 4]);
        }
    }
}
