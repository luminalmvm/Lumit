use std::sync::Arc;

use lumit_core::anim::Animation;
use lumit_core::camera::Place;
use lumit_core::edits::comp_settings::through_lock;
use lumit_core::expression::{ExpressionContext, OnLayer};
use lumit_core::group::retime::{stilled, GroupClocks};
use lumit_core::model::{comp_context, context_reader, Composition, Document};
use lumit_core::model::{Layer, Read, TransformProp};
use lumit_core::ops::Op;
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
