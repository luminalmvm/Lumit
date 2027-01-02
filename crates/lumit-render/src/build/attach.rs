use std::sync::Arc;

use lumit_core::anim::Animation;
use lumit_core::camera::Place;
use lumit_core::edits::comp_settings::through_lock;
use lumit_core::expression::{ExpressionContext, OnLayer};
use lumit_core::group::retime::{stilled, GroupClocks};
use lumit_core::model::{comp_context, context_reader, Composition, Document};
use lumit_core::model::{Layer, Read, TransformProp};
use lumit_core::ops::Op;
use lumit_core::tracking::surface::{fit, on_screen, pin, Picture};
use lumit_core::tracking::{carriers, Follow};
use uuid::Uuid;

pub type Edits = Vec<(TransformProp, Animation)>;

#[must_use]
pub fn parent_ops(
    doc: &Arc<Document>,
    comp: Uuid,
    layer: Uuid,
    parent: Option<Uuid>,
    t_comp: f64,
) -> Vec<Op> {
    attach_ops(doc, (comp, layer), parent, None, t_comp)
}

#[must_use]
pub fn attach_ops(
    doc: &Arc<Document>,
    (comp, layer): (Uuid, Uuid),
    parent: Option<Uuid>,
    follow: Option<Follow>,
    t_comp: f64,
) -> Vec<Op> {
    let mut ops = vec![Op::SetLayerParent {
        comp,
        layer,
        parent,
    }];
    let Some(c) = doc.comp(comp) else {
        return ops;
    };
    let own = GroupClocks::new(c).comp_time(layer, t_comp);
    let c = &*stilled(c, t_comp);
    let Some(l) = c.layers.iter().find(|l| l.id == layer) else {
        return ops;
    };
    let mut child = l.clone();
    (child.parent, child.tracking.follows) = (parent, follow);
    if child.tracking != l.tracking {
        ops.push(Op::SetLayerTracking {
            comp,
            layer,
            tracking: Box::new(child.tracking.clone()),
        });
    }
    let context = Arc::new(ExpressionContext {
        document: doc.clone(),
        comp: Some(comp),
        layer: Some(layer),
        comp_time: own,
        current_depth: 0,
        inputs: None,
    });
    let _on = OnLayer::at(comp_context(doc, c, t_comp), t_comp);
    let edits = super::kept_in_place(c, l, child, t_comp, context);
    ops.extend(
        edits
            .into_iter()
            .map(|(prop, animation)| Op::SetTransformProperty {
                comp,
                layer,
                prop,
                animation,
            }),
    );
    ops
}

#[must_use]
pub fn pin_ops(
    doc: &Arc<Document>,
    (comp, layer): (Uuid, Uuid),
    (tracked, surface): (Uuid, Uuid),
    picture: Picture,
    t_comp: f64,
) -> Option<Vec<Op>> {
    let follow = Follow::on(vec![surface], [true; 3]);
    let mut follow = follow_from(doc.comp(comp)?, tracked, follow, t_comp)?;
    let c = &*stilled(doc.comp(comp)?, t_comp);
    let find = |id: Uuid| c.layers.iter().find(|l| l.id == id);
    let (child, parent) = (find(layer)?, find(tracked)?);
    let mut flat = child.clone();
    flat.switches.three_d = false;
    let context = comp_context(doc, c, t_comp);
    let read = context_reader(&context, t_comp);
    let solves = crate::track::solves_for(doc);
    let on = (parent, parent.tracking.point(surface)?);
    let quad = on_screen(c, on, &flat, t_comp, &read, solves)?;
    let own = lumit_core::orient::placed_in(c, &flat, t_comp, &read, solves).place();
    follow.fit = Some(fit(&own, picture, &quad)?);
    let mut tracking = child.tracking.clone();
    tracking.follows = Some(follow);
    let mut ops = vec![
        Op::SetLayerParent {
            comp,
            layer,
            parent: Some(tracked),
        },
        Op::SetLayerTracking {
            comp,
            layer,
            tracking: Box::new(tracking),
        },
    ];
    if child.switches.three_d {
        ops.push(Op::SetLayerThreeD {
            comp,
            layer,
            three_d: false,
        });
    }
    Some(ops)
}

pub(super) fn level(
    m: [[f32; 4]; 4],
    own: [[f32; 4]; 4],
    layer: &Layer,
    t_comp: f64,
    read: &Read<'_>,
) -> [[f32; 4]; 4] {
    let middle = layer.pin_fit().and_then(|[a, b, c, d, e, f]| {
        let h = [[a, b, c], [d, e, f], [0.0, 0.0, 1.0]];
        Some(Place::warped(&h).invert()?.point((0.5, 0.5, 0.0)))
    });
    if middle.is_none() && [m[0][3], m[1][3], m[2][3]] == [0.0; 3] {
        return m.map(|c| c.map(|v| v / m[3][3]));
    }
    let placed = || lumit_core::model::placement(layer, t_comp, read).position;
    let (x, y, _) = middle.unwrap_or_else(placed);
    let m = glam::Mat4::from_cols_array_2d(&m).as_dmat4();
    let on = m * glam::dvec4(x, y, 0.0, 1.0);
    if on.w <= 1e-6 {
        return glam::Mat4::IDENTITY.to_cols_array_2d();
    }
    let at = on / on.w;
    let along = |c: usize| (m.col(c) - at * m.col(c).w) / on.w;
    let (a, b, c) = (along(0), along(1), along(2));
    let from = at - a * x - b * y;
    let flat = glam::DMat4::from_cols(a, b, c, from);
    let own = glam::Mat4::from_cols_array_2d(&own).as_dmat4();
    if middle.is_none() || own.determinant() == 0.0 {
        return flat.as_mat4().to_cols_array_2d();
    }
    let placed = flat * own;
    let (along, down) = (placed.x_axis, placed.y_axis);
    let tall = (along.x * down.y - along.y * down.x) / (along.x * along.x + along.y * along.y);
    let down = glam::dvec4(-along.y, along.x, 0.0, 0.0) * tall;
    let pivot = own.inverse() * glam::dvec4(x, y, 0.0, 1.0);
    let from = at - along * pivot.x - down * pivot.y;
    let free = glam::DMat4::from_cols(along, down, placed.z_axis, from);
    (free * own.inverse()).as_mat4().to_cols_array_2d()
}

#[must_use]
pub fn without_points(
    doc: &Arc<Document>,
    (comp, layer): (Uuid, Uuid),
    gone: &[Uuid],
    t_comp: f64,
) -> Vec<Op> {
    let Some(c) = doc.comp(comp) else {
        return Vec::new();
    };
    let Some(tracked) = c.layers.iter().find(|l| l.id == layer) else {
        return Vec::new();
    };
    let mut tracking = tracked.tracking.clone();
    tracking.points.retain(|p| !gone.contains(&p.id));
    let mut ops = vec![Op::SetLayerTracking {
        comp,
        layer,
        tracking: Box::new(tracking),
    }];
    for child in c.layers.iter().filter(|l| l.parent == Some(layer)) {
        let Some(follow) = &child.tracking.follows else {
            continue;
        };
        if !follow.points.iter().any(|id| gone.contains(id)) {
            continue;
        }
        let mut left = follow.clone();
        left.points.retain(|id| !gone.contains(id));
        let left = follow_from(c, layer, left, t_comp);
        let parent = left.is_some().then_some(layer);
        let moves = attach_ops(doc, (comp, child.id), parent, left, t_comp);
        ops.extend(through_lock(comp, child, moves));
    }
    ops
}

#[must_use]
pub fn follow_from(
    comp: &Composition,
    tracked: Uuid,
    follow: Follow,
    t_comp: f64,
) -> Option<Follow> {
    let still = stilled(comp, t_comp);
    let row = still.layers.iter().find(|l| l.id == tracked)?;
    follow.anchored(&still, row, t_comp)
}

pub(super) fn unspun(
    comp: &Composition,
    layer: &Layer,
    t_comp: f64,
    read: &Read<'_>,
) -> Option<(Layer, Place)> {
    let follow = layer.tracking.follows.as_ref();
    let follow = follow.filter(|f| !f.position && (f.rotation || f.scale))?;
    let spin = carriers(comp, comp.parent_of(layer)?, layer, t_comp, read).last()?;
    let mut free = layer.clone();
    free.tracking.follows = Some(Follow {
        rotation: false,
        scale: false,
        ..follow.clone()
    });
    Some((free, spin.place()))
}

#[must_use]
pub fn pinned(doc: &Arc<Document>, (comp, layer): (Uuid, Uuid), t_comp: f64) -> Option<[f64; 9]> {
    let still = stilled(doc.comp(comp)?, t_comp);
    let child = still.layers.iter().find(|l| l.id == layer)?;
    let parent = still.parent_of(child)?;
    let context = comp_context(doc, &still, t_comp);
    let read = context_reader(&context, t_comp);
    let solves = crate::track::solves_for(doc);
    let [a, b, c] = pin(&still, parent, child, t_comp, &read, solves)?.warp?;
    Some([a[0], a[1], a[2], b[0], b[1], b[2], c[0], c[1], c[2]])
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ride {
    pub place: Option<Place>,
    pub turn: f64,
    pub size: f64,
}

#[must_use]
pub fn ride(doc: &Arc<Document>, (comp, layer): (Uuid, Uuid), t_comp: f64) -> Option<Ride> {
    let still = stilled(doc.comp(comp)?, t_comp);
    let child = still.layers.iter().find(|l| l.id == layer)?;
    let parent = still.parent_of(child)?;
    let context = comp_context(doc, &still, t_comp);
    let read = context_reader(&context, t_comp);
    let mut on: Vec<_> = carriers(&still, parent, child, t_comp, &read).collect();
    let stays = (child.tracking.follows.as_ref()).is_some_and(|f| !f.position);
    let own = if stays { on.pop() } else { None };
    let placed = on.iter().map(|p| p.place());
    Some(Ride {
        place: placed.reduce(|outer, inner| inner.within(&outer)),
        turn: own.map_or(0.0, |p| p.rotation_deg.2),
        size: own.map_or(1.0, |p| p.scale.0 / 100.0),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
