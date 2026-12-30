use std::collections::HashMap;

use crate::{Image, ModelScene};

const EVERY_EDGE: usize = 20_000;
const LARGEST_EDGE: u32 = 4096;
const MOST_STEPS: u64 = 1 << 28;

type Corner = [f32; 2];

#[must_use]
pub fn uv_lines(scene: &ModelScene, material: usize, width: u32, height: u32) -> Option<Image> {
    let triangles = triangles(scene, material);
    if triangles.is_empty() || width == 0 || height == 0 {
        return None;
    }
    let long = width.max(height).max(LARGEST_EDGE);
    let [width, height] = [width, height]
        .map(|v| (u64::from(v) * u64::from(LARGEST_EDGE) / u64::from(long)).max(1) as u32);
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
    let mut steps = 0;
    for (count, a, b) in edges.into_values() {
        if steps < MOST_STEPS && (!outline_only || count == 1) {
            steps += line(&mut image, a, b);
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
        if p.material.unwrap_or(scene.materials.len()) != material {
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

fn line(image: &mut Image, a: Corner, b: Corner) -> u64 {
    let size = [image.width, image.height].map(f64::from);
    let [from, to] = [a, b].map(|p| [0, 1].map(|k| f64::from(p[k]) * size[k]));
    let (mut start, mut end) = (0.0_f64, 1.0_f64);
    for k in [0, 1] {
        let run = to[k] - from[k];
        if run == 0.0 {
            if !(0.0..=size[k]).contains(&from[k]) {
                return 0;
            }
            continue;
        }
        let (p, q) = (-from[k] / run, (size[k] - from[k]) / run);
        start = start.max(p.min(q));
        end = end.min(p.max(q));
    }
    if start > end {
        return 0;
    }
    let at = |f: f64| [0, 1].map(|k| from[k] + (to[k] - from[k]) * f);
    let (from, to) = (at(start), at(end));
    let run = [to[0] - from[0], to[1] - from[1]];
    let steps = run[0].abs().max(run[1].abs()).ceil().max(1.0) as u32;
    for i in 0..=steps {
        let f = f64::from(i) / f64::from(steps);
        let x = ((from[0] + run[0] * f) as u32).min(image.width - 1) as usize;
        let y = ((from[1] + run[1] * f) as u32).min(image.height - 1) as usize;
        let at = (y * image.width as usize + x) * 4;
        if let Some(pixel) = image.rgba8.get_mut(at..at + 4) {
            pixel.copy_from_slice(&[255; 4]);
        }
    }
    u64::from(steps)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::{Material, Mesh, Primitive};

    fn scene(uv0: Vec<Corner>, material: Option<usize>) -> ModelScene {
        ModelScene {
            materials: vec![Material::default()],
            meshes: vec![Mesh {
                primitives: vec![Primitive {
                    indices: (0..uv0.len() as u32).collect(),
                    uv0,
                    material,
                    ..Primitive::default()
                }],
                ..Mesh::default()
            }],
            ..ModelScene::default()
        }
    }

    #[test]
    fn lines_stop_at_the_edge_of_the_picture_however_far_they_run() {
        let far = vec![[0.5, 0.25], [1e9, 0.25], [0.5, 1e9]];
        let near = vec![[-0.5, 0.25], [1.5, 0.25], [0.5, 0.9]];
        assert!(uv_lines(&scene(far, Some(0)), 0, 64, 64).is_some());
        let drawn = uv_lines(&scene(near, Some(0)), 0, 64, 64).unwrap();
        assert_eq!((drawn.width, drawn.height), (64, 64));
        assert!(drawn.rgba8.chunks(4).any(|p| p[3] == 255));
    }

    #[test]
    fn a_large_picture_gets_smaller_lines_and_bare_faces_get_none() {
        let faces = vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
        let drawn = uv_lines(&scene(faces.clone(), Some(0)), 0, 16384, 8192).unwrap();
        assert_eq!((drawn.width, drawn.height), (4096, 2048));
        assert!(uv_lines(&scene(faces, None), 0, 64, 64).is_none());
    }
}
