use std::cell::RefCell;
use std::sync::{Arc, Weak};

use glam::{Mat4, Vec3};
use lumit_core::fx::points::stepped::collider::Collider;
use lumit_core::model::LayerKind;
use lumit_scene::ModelScene;

use super::Source;

struct Surface {
    scene: Weak<ModelScene>,
    key: blake3::Hash,
    points: Vec<Vec3>,
}

thread_local! {
    static LAST: RefCell<Option<Surface>> = const { RefCell::new(None) };
}

fn samples(points: &[[f64; 3]]) -> Vec<Vec3> {
    let mut result = Vec::new();
    let distance = |p: &[[f64; 3]]| (p[1][0] - p[0][0]).hypot(p[1][2] - p[0][2]);
    let length: f64 = points.windows(2).map(distance).sum();
    let step = (length / 4096.).max(1.);
    for pair in points.windows(2) {
        let n = (distance(pair) / step).ceil().clamp(1., 4096.) as usize;
        let [a, b] = [pair[0], pair[1]].map(|v| Vec3::from_array(v.map(|x| x as f32)));
        result.extend((0..n).map(|i| a.lerp(b, i as f32 / n as f32)));
    }
    if let Some(last) = points.last() {
        result.push(Vec3::from_array(last.map(|v| v as f32)))
    }
    result
}

struct Heights {
    points: Vec<Vec3>,
    order: Vec<usize>,
    axis: usize,
    top: Vec<f32>,
}

impl Heights {
    fn new(points: Vec<Vec3>) -> Self {
        let low = points
            .iter()
            .copied()
            .fold(Vec3::splat(f32::INFINITY), Vec3::min);
        let span = points
            .iter()
            .copied()
            .fold(Vec3::splat(f32::NEG_INFINITY), Vec3::max)
            - low;
        let axis = if span.x >= span.z { 0 } else { 2 };
        let mut order: Vec<_> = (0..points.len()).collect();
        order.sort_unstable_by(|&a, &b| points[a][axis].total_cmp(&points[b][axis]));
        Self {
            axis,
            order,
            top: vec![f32::INFINITY; points.len()],
            points,
        }
    }

    fn triangle(&mut self, a: Vec3, b: Vec3, c: Vec3) {
        let k = self.axis;
        let low = a.min(b).min(c);
        let high = a.max(b).max(c);
        let lo = self.order.partition_point(|&i| self.points[i][k] < low[k]);
        let hi = self
            .order
            .partition_point(|&i| self.points[i][k] <= high[k]);
        let u = b - a;
        let v = c - a;
        let det = u.x * v.z - u.z * v.x;
        if det.abs() < 1e-10 || lo >= hi {
            return;
        }
        for &i in &self.order[lo..hi] {
            let p = self.points[i] - a;
            let s = (p.x * v.z - p.z * v.x) / det;
            let t = (p.z * u.x - p.x * u.z) / det;
            if s >= -1e-5 && t >= -1e-5 && s + t <= 1.00001 {
                self.top[i] = self.top[i].min(a.y + s * u.y + t * v.y);
            }
        }
    }
}
pub(super) fn lay(src: &Source<'_>, lt: f64, points: &mut Vec<[f64; 3]>) -> Option<()> {
    let Some(id) = src.inst.layer_ref("hug_surface") else {
        return Some(());
    };
    let layer = src.comp.layers.iter().find(|l| l.id == id)?;
    let LayerKind::Model { item, settings } = &layer.kind else {
        return None;
    };
    let scene = crate::model::scene(src.doc, *item)?;
    let tc = lt + src.layer.start_offset.0.to_f64();
    let place = Collider::of_in_3d(src.doc, src.comp, src.layer, layer, tc, &src.context(tc));
    let size = (src.comp.width as f32, src.comp.height as f32);
    let matrix = super::colliders::place_mat(place.to_layer())
        * Mat4::from_cols_array_2d(&crate::model::model_to_comp(settings, &scene.bounds, size));
    let take = crate::model_motion::clip_of(settings, &scene);
    let mut hash = blake3::Hasher::new();
    for n in matrix.to_cols_array() {
        hash.update(&n.to_le_bytes());
    }
    for n in points.iter().flatten() {
        hash.update(&n.to_le_bytes());
    }
    if let Some(clip) = take {
        hash.update(clip.name.as_bytes());
    }
    let key = hash.finalize();
    let offset = src.inputs(lt)?.rows.strands.path_height;
    let copy = |path: &mut Vec<[f64; 3]>, saved: &Surface| {
        path.clear();
        path.extend(
            saved
                .points
                .iter()
                .map(|p| [f64::from(p.x), f64::from(p.y - offset), f64::from(p.z)]),
        );
    };
    if LAST.with_borrow(|slot| {
        if let Some(saved) = slot
            .as_ref()
            .filter(|s| s.key == key && s.scene.as_ptr() == Arc::as_ptr(&scene))
        {
            copy(points, saved);
            true
        } else {
            false
        }
    }) {
        return Some(());
    }
    let mut heights = Heights::new(samples(points));
    let posed = lumit_scene::pose::pose(&scene, take.map(|clip| (clip, 0.)), &[]);
    for (k, node) in scene.nodes.iter().enumerate() {
        let Some(mesh) = node.mesh.and_then(|m| scene.meshes.get(m)) else {
            continue;
        };
        let mover = posed.mover(&scene, k);
        for p in &mesh.primitives {
            let corner = |i: u32| {
                mover
                    .vertex(p, i as usize)
                    .map(|v| matrix.transform_point3(v))
            };
            for (i, tri) in p.indices.chunks_exact(3).enumerate() {
                if i % 4096 == 0 && crate::cancel::requested() {
                    return None;
                }
                if let (Some(a), Some(b), Some(c)) =
                    (corner(tri[0]), corner(tri[1]), corner(tri[2]))
                {
                    heights.triangle(a, b, c);
                }
            }
        }
    }
    for (p, y) in heights.points.iter_mut().zip(heights.top) {
        if y.is_finite() {
            p.y = y;
        }
    }
    let saved = Surface {
        scene: Arc::downgrade(&scene),
        key,
        points: heights.points,
    };
    copy(points, &saved);
    LAST.set(Some(saved));
    Some(())
}
