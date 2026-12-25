use super::*;
use crate::group::retime::GroupClocks;

#[must_use]
pub fn placements_on_clocks(
    comp: &Composition,
    layer: &Layer,
    t: f64,
    context: &Arc<ExpressionContext>,
    solves: Solves<'_>,
) -> Vec<(Uuid, Placement)> {
    if layer.parent.is_none() {
        return Vec::new();
    }
    let clocks = GroupClocks::new(comp);
    if clocks.is_empty() {
        return parent_placements(comp, layer, t, &context_reader(context, t), solves);
    }
    let chain = layer_parent_chain(comp, layer.id);
    let ancestors = chain
        .iter()
        .rev()
        .filter_map(|id| comp.layers.iter().find(|l| l.id == *id));
    ancestors
        .map(|a| {
            let (at, own) = own_clock(&clocks, a, t, context);
            let read = context_reader(&own, at);
            (a.id, parent_placement(comp, a, at, &read, solves))
        })
        .collect()
}

#[must_use]
pub fn own_clock(
    clocks: &GroupClocks<'_>,
    layer: &Layer,
    t: f64,
    context: &Arc<ExpressionContext>,
) -> (f64, Arc<ExpressionContext>) {
    if clocks.is_empty() {
        return (t, context.clone());
    }
    let at = clocks.comp_time(layer.id, t);
    let own = ExpressionContext {
        comp_time: at,
        ..(**context).clone()
    };
    (at, Arc::new(own))
}

/// `layer`'s placement as a parent: a solved camera is placed by its solve.
pub(crate) fn parent_placement(
    comp: &Composition,
    layer: &Layer,
    t: f64,
    read: &Read<'_>,
    solves: Solves<'_>,
) -> Placement {
    let mut p = crate::orient::placed_in(comp, layer, t, read, solves);
    let (dx, dy) = art_shift(layer, crate::time::layer_time(t, layer.start_offset.0));
    p.anchor.0 += dx;
    p.anchor.1 += dy;
    let solved = matches!(
        layer.kind,
        LayerKind::Camera {
            solve_link: Some(_),
            ..
        }
    );
    if let Some((doc, store)) = solves.filter(|_| solved) {
        if let Some(own) = crate::track::own_camera_pose_of(doc, comp, layer, t, store) {
            p.position = own.pose.position;
            p.rotation_deg = own.pose.rotation_deg;
        }
    }
    p
}
