use std::sync::Arc;

use glam::{DMat4, DVec3, Mat4};
use lumit_core::expression::ExpressionContext;
use lumit_core::grade::groups;
use lumit_core::model::{Composition, Document};
use uuid::Uuid;

pub struct FilmShape {
    own: DMat4,
    edges: Vec<[DVec3; 2]>,
}

impl FilmShape {
    #[must_use]
    pub fn of(doc: &Arc<Document>, comp: &Composition, layer: Uuid, t: f64) -> Option<Self> {
        let stored = comp.layers.iter().find(|l| l.id == layer)?;
        let lt = lumit_core::time::layer_time(t, stored.start_offset.0);
        let layer = &*groups::seen_at(doc, stored, lt);
        let context = Arc::new(ExpressionContext {
            document: Arc::clone(doc),
            comp: Some(comp.id),
            layer: Some(layer.id),
            comp_time: t,
            ..ExpressionContext::detached()
        });
        let at = lumit_core::fx::temporal::effect_time_on(layer, lt);
        let (_, bed) = crate::build::film_path::bed(doc, layer, at, &context)?;
        let own = crate::placement::own_placement(layer, t, &context);
        let own = Mat4::from_cols_array_2d(&own).as_dmat4();
        let edge = |row: &lumit_core::ribbon::Row| {
            let [at, across] = [row.at, row.across].map(DVec3::from_array);
            [-0.5, 0.5].map(|side| at + across * side * bed.width)
        };
        (own.determinant() != 0.0).then(|| Self {
            own,
            edges: bed.laid().iter().map(edge).collect(),
        })
    }

    #[must_use]
    pub fn corners(&self) -> [[f32; 3]; 8] {
        let points = self.edges.iter().flatten();
        let (low, high) = points.fold((DVec3::MAX, DVec3::MIN), |(low, high), p| {
            (low.min(*p), high.max(*p))
        });
        let back = self.own.inverse();
        std::array::from_fn(|i| {
            let pick = |k: usize| [low[k], high[k]][i >> k & 1];
            let at = DVec3::new(pick(0), pick(1), pick(2));
            back.transform_point3(at).as_vec3().to_array()
        })
    }

    #[must_use]
    pub fn hit(&self, from: [f64; 3], way: [f64; 3]) -> Option<f64> {
        let from = self.own.transform_point3(DVec3::from_array(from));
        let way = self.own.transform_vector3(DVec3::from_array(way));
        let quads = self.edges.windows(2).flat_map(|pair| {
            let ([a, b], [c, d]) = (pair[0], pair[1]);
            [[a, b, c], [c, b, d]]
        });
        quads
            .filter_map(|corners| met(from, way, corners))
            .min_by(f64::total_cmp)
    }
}

fn met(from: DVec3, way: DVec3, [a, b, c]: [DVec3; 3]) -> Option<f64> {
    let (ab, ac) = (b - a, c - a);
    let p = way.cross(ac);
    let det = ab.dot(p);
    if det == 0.0 {
        return None;
    }
    let to = from - a;
    let q = to.cross(ab);
    let (u, v, along) = (to.dot(p) / det, way.dot(q) / det, ac.dot(q) / det);
    (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && along > 0.0).then_some(along)
}
