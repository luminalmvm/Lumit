use std::sync::Arc;

use glam::DVec3;
use lumit_core::fx::effects::film_strip::film::Shape;
use lumit_core::ribbon::{cross, Row};
use lumit_scene::{
    AlphaMode, Bounds, Image, Material, Mesh, ModelScene, Node, Primitive, Texture, TextureRef,
    Wrap,
};

use super::{point, Piece, Strip, WIDER};
use crate::extrude::{kept, name_of, SCENES, SCENE_BYTES};

const ACROSS: usize = 7;
const CUT: [usize; 2] = [32, 192];

fn sides() -> impl Iterator<Item = f64> {
    (0..ACROSS).map(|j| j as f64 / (ACROSS - 1) as f64 - 0.5)
}

pub(super) fn scene(
    ribbon: &Strip<'_>,
    pieces: &[Piece],
    [w, h]: [f32; 2],
    material: &Material,
) -> Arc<ModelScene> {
    let mut name = started(b"film-path/", ribbon);
    for piece in pieces {
        for v in piece.inner {
            name.update(&v.to_le_bytes());
        }
    }
    name.update(&w.to_le_bytes()).update(&h.to_le_bytes());
    kept(&SCENES, SCENE_BYTES, name_of(&name), || {
        let primitives = pieces.iter().map(|piece| {
            let [left, top, long, tall] = piece.inner;
            let [from, to] = piece.along;
            let on = |row: &Row, side: f64| {
                let part = ((row.along - from) / (to - from).max(1e-9)) as f32;
                [
                    (left + part * long) / w,
                    (top + (side as f32 + 0.5) * tall) / h,
                ]
            };
            sheet(ribbon, &ribbon.rows[piece.rows.clone()], &on)
        });
        whole(primitives.collect(), material.clone(), Vec::new())
    })
}

pub(super) fn casting(
    ribbon: &Strip<'_>,
    pieces: &[Piece],
    shape: &Shape,
    ([tail, head], hole, phase): ([f64; 2], f64, f64),
) -> Arc<ModelScene> {
    let phase = (phase * 8.0).round() / 8.0;
    let mut name = started(b"film-path-casts/", ribbon);
    for v in [tail, head, hole, phase] {
        name.update(&v.to_le_bytes());
    }
    let film = &shape.film;
    for v in film.hole.iter().chain([&film.width, &film.hole_pitch]) {
        name.update(&v.to_le_bytes());
    }
    name.update(&[u8::from(shape.both_sides)]);
    let front = ribbon.front;
    kept(&SCENES, SCENE_BYTES, name_of(&name), || {
        let there = |rows: &&[Row]| {
            let ends = [rows.first(), rows.last()].map(|r| r.map_or(0.0, |r| r.along));
            ends[1] > tail && ends[0] < head
        };
        let on = |row: &Row, side: f64| {
            let along = front * row.along.clamp(tail, head) / hole + phase + 0.5;
            [along as f32, (0.5 + side * WIDER) as f32]
        };
        let rows = pieces.iter().map(|p| &ribbon.rows[p.rows.clone()]);
        let primitives = rows.filter(there).map(|rows| sheet(ribbon, rows, &on));
        let material = Material {
            name: "Film".to_owned(),
            alpha_mode: AlphaMode::Mask,
            alpha_cutoff: 0.5,
            double_sided: true,
            base_colour_texture: Some(TextureRef {
                texture: 0,
                uv_set: 0,
                transform: None,
            }),
            ..Material::default()
        };
        whole(primitives.collect(), material, vec![holes(shape)])
    })
}

fn holes(shape: &Shape) -> Texture {
    let film = &shape.film;
    let [wide, tall, round, margin] = film.hole;
    let [w, h] = CUT;
    let near = margin + wide / 2.0;
    let middles = [Some(near), shape.both_sides.then_some(film.width - near)];
    let cut = |x: f32, y: f32| {
        middles.iter().flatten().any(|middle| {
            let q = [(x - middle).abs() - wide / 2.0, y.abs() - tall / 2.0].map(|v| v + round);
            let past = q.map(|v| v.max(0.0));
            past[0].hypot(past[1]) + q[0].max(q[1]).min(0.0) < round
        })
    };
    let mut rgba8 = Vec::with_capacity(w * h * 4);
    for j in 0..h {
        let x = (j as f32 + 0.5) / h as f32 * film.width;
        for i in 0..w {
            let y = ((i as f32 + 0.5) / w as f32 - 0.5) * film.hole_pitch;
            rgba8.extend([255, 255, 255, if cut(x, y) { 0 } else { 255 }]);
        }
    }
    Texture {
        image: Some(Image {
            width: w as u32,
            height: h as u32,
            rgba8,
        }),
        wrap_v: Wrap::Clamp,
        ..Texture::default()
    }
}

fn started(kind: &[u8], ribbon: &Strip<'_>) -> blake3::Hasher {
    let mut name = blake3::Hasher::new();
    name.update(kind);
    let laid = [ribbon.width, ribbon.cup, ribbon.across, ribbon.front];
    let rows = ribbon.rows.iter();
    let rows = rows.flat_map(|r| [r.at, r.ahead, r.across, [r.along, 0.0, 0.0]].concat());
    for v in laid.into_iter().chain(rows) {
        name.update(&v.to_le_bytes());
    }
    name
}

fn sheet(ribbon: &Strip<'_>, rows: &[Row], on: &dyn Fn(&Row, f64) -> [f32; 2]) -> Primitive {
    let mut out = Primitive {
        material: Some(0),
        ..Primitive::default()
    };
    let Strip {
        width, cup, across, ..
    } = *ribbon;
    for row in rows {
        let over = point(row.across) * across;
        let facing = point(cross(row.ahead, row.across)) * ribbon.front;
        for side in sides() {
            let b = side * 2.0;
            let at = point(row.at) + over * side * width * WIDER - facing * cup * (b * b - 0.4);
            let normal = facing + over * 4.0 * cup * b / width;
            out.positions.push(at.as_vec3().to_array());
            out.normals
                .push(normal.normalize_or_zero().as_vec3().to_array());
            out.uv0.push(on(row, side));
        }
    }
    let straight = across * ribbon.front > 0.0;
    let wide = ACROSS as u32;
    for i in 0..(rows.len() as u32).saturating_sub(1) {
        for j in 0..wide - 1 {
            let a = i * wide + j;
            let (ahead, beside) = (a + wide, a + 1);
            let faces = match straight {
                true => [a, ahead, beside, ahead, ahead + 1, beside],
                false => [a, beside, ahead, ahead, beside, ahead + 1],
            };
            out.indices.extend(faces);
        }
    }
    out
}

fn whole(primitives: Vec<Primitive>, material: Material, textures: Vec<Texture>) -> ModelScene {
    let points = primitives.iter().flat_map(|p| &p.positions);
    let (mut low, mut high) = (DVec3::MAX, DVec3::MIN);
    for p in points {
        let p = DVec3::from_array(p.map(f64::from));
        (low, high) = (low.min(p), high.max(p));
    }
    if low.x > high.x {
        (low, high) = (DVec3::ZERO, DVec3::ZERO);
    }
    let bounds = Bounds {
        min: low.as_vec3().to_array(),
        max: high.as_vec3().to_array(),
    };
    ModelScene {
        nodes: vec![Node {
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0; 3],
            mesh: Some(0),
            ..Node::default()
        }],
        roots: vec![0],
        meshes: vec![Mesh {
            name: String::new(),
            primitives,
            bounds,
        }],
        materials: vec![material],
        textures,
        bounds,
        ..ModelScene::default()
    }
}
