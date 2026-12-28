use std::collections::{hash_map::Entry, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};

use glam::{Mat4, Vec2, Vec3};

use crate::files::{Reader, VERTEX_BYTES};
use crate::{
    Channel, Clip, Interpolation, Mesh, ModelScene, MorphTarget, Node, Path, Primitive, SceneError,
};

pub(crate) const MOST_MOVING: usize = if usize::BITS > 32 { 2 << 30 } else { 1 << 29 };

pub(crate) const CORNER_BYTES: usize = 64;

#[derive(Default)]
pub(crate) struct Faces<'a> {
    points: &'a [[f32; 3]],
    starts: Vec<u32>,
    pub corners: Vec<u32>,
    pub normals: Vec<[f32; 3]>,
    pub uv0: Vec<[f32; 2]>,
    pub uv1: Vec<[f32; 2]>,
    pub colours: Vec<[f32; 4]>,
    moving: Vec<u64>,
}

impl<'a> Faces<'a> {
    pub fn new(
        r: &mut Reader,
        points: &'a [[f32; 3]],
        sizes: impl IntoIterator<Item = u32>,
        corners: Vec<u32>,
    ) -> Result<Self, SceneError> {
        r.check()?;
        let mut starts = vec![0];
        let mut end = 0u32;
        for size in sizes {
            end = end.checked_add(size).ok_or_else(|| r.too_large())?;
            starts.push(end);
        }
        if end as usize != corners.len() {
            return Err(r.fail("its faces don't add up"));
        }
        if corners.iter().any(|&c| c as usize >= points.len()) {
            return Err(r.fail("a mesh points past its own vertices"));
        }
        Ok(Self {
            points,
            starts,
            corners,
            ..Self::default()
        })
    }

    pub fn count(&self) -> usize {
        self.starts.len() - 1
    }

    fn range(&self, face: usize) -> std::ops::Range<usize> {
        let at = |k: usize| self.starts.get(k).map_or(0, |&s| s as usize);
        at(face)..at(face + 1)
    }

    pub fn owner(&self, corner: usize) -> usize {
        self.starts
            .partition_point(|&s| s as usize <= corner)
            .saturating_sub(1)
    }

    pub fn shade(&self, points: &[[f32; 3]], smooth: bool) -> Vec<[f32; 3]> {
        let at = |corner: u32| Vec3::from(points.get(corner as usize).copied().unwrap_or_default());
        let mut out = Vec::with_capacity(self.corners.len());
        let mut sums = vec![Vec3::ZERO; if smooth { points.len() } else { 0 }];
        for face in 0..self.count() {
            let corners = &self.corners[self.range(face)];
            let shape: Vec<Vec3> = corners.iter().map(|&c| at(c)).collect();
            let up = area(&shape).normalize_or(Vec3::Y);
            if !smooth {
                out.extend(std::iter::repeat_n(up.to_array(), shape.len()));
                continue;
            }
            let n = shape.len();
            for (k, &corner) in corners.iter().enumerate() {
                let (a, b) = (
                    shape[(k + n - 1) % n] - shape[k],
                    shape[(k + 1) % n] - shape[k],
                );
                let angle = a.angle_between(b);
                if angle.is_finite() {
                    sums[corner as usize] += up * angle;
                }
            }
        }
        if smooth {
            let sum = |&c: &u32| sums[c as usize].normalize_or(Vec3::Y).to_array();
            out.extend(self.corners.iter().map(sum));
        }
        out
    }

    pub fn primitive(
        &self,
        r: &mut Reader,
        faces: impl IntoIterator<Item = usize>,
        material: Option<usize>,
    ) -> Result<(Primitive, Vec<u32>), SceneError> {
        let mut p = Primitive {
            material,
            ..Primitive::default()
        };
        let mut from = Vec::new();
        let mut made: HashMap<u64, u32> = HashMap::new();
        let mut cuts = Vec::new();
        for face in faces {
            let range = self.range(face);
            r.take(range.len().saturating_mul(16))?;
            let shape: Vec<Vec3> = self.corners[range.clone()]
                .iter()
                .map(|&c| self.points[c as usize].into())
                .collect();
            cuts.clear();
            cut(r, &shape, &mut cuts);
            for &k in &cuts {
                let c = range.start + k;
                let v = match made.entry(self.key(c)) {
                    Entry::Occupied(kept) => *kept.get(),
                    Entry::Vacant(new) => {
                        r.take(VERTEX_BYTES)?;
                        p.positions.push(self.points[self.corners[c] as usize]);
                        p.normals.extend(self.normals.get(c));
                        p.uv0.extend(self.uv0.get(c));
                        p.uv1.extend(self.uv1.get(c));
                        p.colours.extend(self.colours.get(c));
                        from.push(c as u32);
                        *new.insert(from.len() as u32 - 1)
                    }
                };
                p.indices.push(v);
            }
        }
        for list in [&mut p.uv0, &mut p.uv1] {
            if list.len() != from.len() {
                list.clear();
            }
        }
        if p.normals.len() != from.len() {
            p.normals.clear();
        }
        if p.colours.len() != from.len() {
            p.colours.clear();
        }
        Ok((p, from))
    }

    pub fn seam(&mut self, turned: &[[f32; 3]]) {
        self.moving.resize(turned.len(), 0);
        for (seam, turned) in self.moving.iter_mut().zip(turned) {
            let mut h = DefaultHasher::new();
            (*seam, turned.map(f32::to_bits)).hash(&mut h);
            *seam = h.finish();
        }
    }

    pub fn shift(&self, from: &[u32], now: &[[f32; 3]], turned: &[[f32; 3]]) -> MorphTarget {
        let less = |a: [f32; 3], b: [f32; 3]| (Vec3::from(a) - Vec3::from(b)).to_array();
        let moved = |&c: &u32| {
            let v = self.corners[c as usize] as usize;
            less(now[v], self.points[v])
        };
        let turn = |&c: &u32| less(turned[c as usize], self.normals[c as usize]);
        MorphTarget {
            positions: from.iter().map(moved).collect(),
            normals: from.iter().map(turn).collect(),
            ..MorphTarget::default()
        }
    }

    fn key(&self, c: usize) -> u64 {
        let mut h = DefaultHasher::new();
        self.corners[c].hash(&mut h);
        self.normals
            .get(c)
            .map(|n| n.map(f32::to_bits))
            .hash(&mut h);
        self.uv0.get(c).map(|n| n.map(f32::to_bits)).hash(&mut h);
        self.uv1.get(c).map(|n| n.map(f32::to_bits)).hash(&mut h);
        self.colours
            .get(c)
            .map(|n| n.map(f32::to_bits))
            .hash(&mut h);
        self.moving.get(c).hash(&mut h);
        h.finish()
    }
}

fn area(shape: &[Vec3]) -> Vec3 {
    let Some((&first, rest)) = shape.split_first() else {
        return Vec3::ZERO;
    };
    rest.windows(2)
        .map(|w| (w[0] - first).cross(w[1] - first))
        .sum()
}

fn cut(r: &mut Reader, shape: &[Vec3], out: &mut Vec<usize>) {
    let n = shape.len();
    let up = area(shape).normalize_or(Vec3::Y);
    let turn = |a: usize, b: usize, c: usize| {
        let across = (shape[b] - shape[a]).cross(shape[c] - shape[b]);
        across.dot(up)
    };
    if n < 3 {
        return;
    }
    if n == 4 && (turn(0, 1, 2) < 0.0 || turn(2, 3, 0) < 0.0) {
        out.extend([0, 1, 3, 1, 2, 3]);
        return;
    }
    let mut left: Vec<usize> = (0..n).collect();
    let hollow = n > 4 && (0..n).any(|k| turn(k, (k + 1) % n, (k + 2) % n) < 0.0);
    if hollow {
        let (u, v) = up.any_orthonormal_pair();
        let v = if u.cross(v).dot(up) < 0.0 { -v } else { v };
        let flat: Vec<Vec2> = shape
            .iter()
            .map(|p| Vec2::new(p.dot(u), p.dot(v)))
            .collect();
        let (mut at, mut missed) = (0, 0);
        while left.len() > 3 && missed < left.len() {
            let m = left.len();
            if r.budget.take_work(m as u64).is_err() || r.check().is_err() {
                break;
            }
            let (a, b, c) = (left[(at + m - 1) % m], left[at % m], left[(at + 1) % m]);
            if ear(&flat, &left, [a, b, c]) {
                out.extend([a, b, c]);
                left.remove(at % m);
                missed = 0;
            } else {
                at += 1;
                missed += 1;
            }
            at %= left.len();
        }
    }
    for k in 1..left.len() - 1 {
        out.extend([left[0], left[k], left[k + 1]]);
    }
}

fn ear(flat: &[Vec2], left: &[usize], [a, b, c]: [usize; 3]) -> bool {
    let side = |p: Vec2, q: Vec2, x: Vec2| (q - p).perp_dot(x - p);
    let (p, q, s) = (flat[a], flat[b], flat[c]);
    side(p, q, s) > 0.0
        && !left.iter().any(|&k| {
            let x = flat[k];
            let corner = x == p || x == q || x == s;
            !corner && side(p, q, x) >= 0.0 && side(q, s, x) >= 0.0 && side(s, p, x) >= 0.0
        })
}

const DEEPEST: usize = 512;

#[derive(Default)]
pub(crate) struct Tree {
    pub nodes: Vec<Node>,
    sizes: Vec<(usize, usize)>,
}

impl Tree {
    pub fn add(
        &mut self,
        r: &mut Reader,
        parent: Option<usize>,
        node: Node,
    ) -> Result<usize, SceneError> {
        let above = parent.and_then(|p| self.sizes.get(p)).copied();
        let (depth, path) = above.unwrap_or_default();
        let path = path + node.name.len() + 12;
        if depth >= DEEPEST {
            return Err(r.too_large());
        }
        r.take(512 + path)?;
        let at = self.nodes.len();
        if let Some(parent) = parent.and_then(|p| self.nodes.get_mut(p)) {
            parent.children.push(at);
        }
        self.sizes.push((depth + 1, path));
        self.nodes.push(node);
        Ok(at)
    }
}

pub(crate) fn turns(
    clip: &mut Clip,
    node: usize,
    interpolation: Interpolation,
    times: &[f32],
    places: &[Mat4],
) {
    let mut lists = [const { Vec::new() }; 3];
    for &m in places {
        let (at, turn, scale) = placed(m);
        lists[0].extend(at);
        lists[1].extend(turn);
        lists[2].extend(scale);
    }
    let paths = [
        (Path::Translation, 3),
        (Path::Rotation, 4),
        (Path::Scale, 3),
    ];
    for (values, (path, width)) in lists.into_iter().zip(paths) {
        if values.chunks(width).any(|v| v != &values[..width]) {
            clip.duration = times.last().copied().unwrap_or(0.0).max(clip.duration);
            clip.channels.push(Channel {
                node,
                path,
                interpolation,
                times: times.to_vec(),
                values,
            });
        }
    }
}

pub(crate) fn flow(
    r: &mut Reader,
    clip: &mut Clip,
    node: usize,
    times: &[f32],
) -> Result<(), SceneError> {
    for (k, near) in times.windows(2).enumerate() {
        r.take(120)?;
        let times: Vec<f32> = near.iter().chain(times.get(k + 2)).copied().collect();
        clip.channels.push(Channel {
            node,
            path: Path::Weight(k as u16),
            interpolation: Interpolation::Linear,
            values: [0.0, 1.0, 0.0][..times.len()].to_vec(),
            times,
        });
    }
    Ok(())
}

pub(crate) fn heaviest(mine: &mut Vec<(f32, u16)>) -> ([u16; 4], [f32; 4]) {
    mine.sort_by(|a, b| b.0.total_cmp(&a.0));
    mine.truncate(4);
    let total: f32 = mine.iter().map(|m| m.0).sum();
    let mut joints = [0; 4];
    let mut shares = [1.0, 0.0, 0.0, 0.0];
    for (k, &(share, joint)) in mine.iter().enumerate() {
        joints[k] = joint;
        shares[k] = share / total;
    }
    (joints, shares)
}

pub(crate) fn stand(p: [f32; 3]) -> [f32; 3] {
    [p[0], p[2], -p[1]]
}

pub(crate) fn placed(m: Mat4) -> ([f32; 3], [f32; 4], [f32; 3]) {
    let (scale, turn, at) = m.to_scale_rotation_translation();
    let or = |v: Vec3, other: Vec3| if v.is_finite() { v } else { other }.to_array();
    let turn = if turn.is_finite() && turn.length_squared() > 0.0 {
        turn.normalize()
    } else {
        glam::Quat::IDENTITY
    };
    (or(at, Vec3::ZERO), turn.to_array(), or(scale, Vec3::ONE))
}

pub(crate) fn placed_by(kind: &str, v: &[f32]) -> Mat4 {
    let three = |k: usize| {
        Vec3::from(std::array::from_fn(|i| {
            v.get(k + i).copied().unwrap_or(0.0)
        }))
    };
    match kind {
        "matrix" if v.len() >= 16 => Mat4::from_cols_slice(&v[..16]).transpose(),
        "translate" => Mat4::from_translation(three(0)),
        "rotate" => match (three(0).try_normalize(), v.get(3)) {
            (Some(axis), Some(angle)) => Mat4::from_axis_angle(axis, angle.to_radians()),
            _ => Mat4::IDENTITY,
        },
        "scale" if v.len() >= 3 => Mat4::from_scale(three(0)),
        "lookat" if v.len() >= 9 => {
            let m = Mat4::look_at_rh(three(0), three(3), three(6)).inverse();
            Some(m).filter(Mat4::is_finite).unwrap_or_default()
        }
        _ => Mat4::IDENTITY,
    }
}

pub(crate) fn node(name: String, at: Mat4) -> Node {
    let (translation, rotation, scale) = placed(at);
    Node {
        name,
        translation,
        rotation,
        scale,
        ..Node::default()
    }
}

pub(crate) fn one_mesh(r: &Reader, primitive: Primitive) -> ModelScene {
    let name = r.path.file_stem();
    let name = name.map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    ModelScene {
        nodes: vec![Node {
            mesh: Some(0),
            ..node(name.clone(), Mat4::IDENTITY)
        }],
        meshes: vec![Mesh {
            name,
            primitives: vec![primitive],
            ..Mesh::default()
        }],
        ..ModelScene::default()
    }
}

pub(crate) fn linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}
