use super::{
    feed_f64, feed_layer_clocked, Arc, Composition, Document, Quality, SourceStamper, Uuid,
};

pub(super) fn feed_parents(
    h: &mut blake3::Hasher,
    doc: &Arc<Document>,
    comp: &Composition,
    layer: &lumit_core::model::Layer,
    t: f64,
    stamper: &dyn SourceStamper,
) {
    let context = lumit_core::model::comp_context(doc, comp, t);
    let solves = stamper.solves().map(|store| (doc, store));
    use lumit_core::model::parent_placement::placements_on_clocks;
    for (_, p) in placements_on_clocks(comp, layer, t, &context, solves) {
        for v in [
            p.position.0,
            p.position.1,
            p.position.2,
            p.anchor.0,
            p.anchor.1,
            p.scale.0,
            p.scale.1,
            p.rotation_deg.2,
            p.rotation_deg.0,
            p.rotation_deg.1,
        ]
        .into_iter()
        .chain(
            (p.anchor.2 != 0.0 || p.scale.2 != 100.0)
                .then_some([p.anchor.2, p.scale.2])
                .into_iter()
                .flatten(),
        ) {
            feed_f64(h, v);
        }
        for v in p.warp.iter().flatten().flatten() {
            feed_f64(h, *v);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn feed_layer(
    h: &mut blake3::Hasher,
    doc: &Arc<Document>,
    comp: &Composition,
    layer: &lumit_core::model::Layer,
    t: f64,
    lt: f64,
    quality: Quality,
    stamper: &dyn SourceStamper,
    visited: &mut Vec<Uuid>,
) -> Option<()> {
    let clocks = lumit_core::group::retime::GroupClocks::new(comp);
    let lt = if clocks.groups(layer.id).is_empty() {
        lt
    } else {
        clocks.local_time(layer, t)
    };
    let worn = lumit_core::sequence::transition::read_at(doc, layer, lt);
    let layer = worn.as_ref().unwrap_or(layer);
    feed_layer_clocked(
        h, doc, comp, layer, t, lt, quality, stamper, visited, &clocks,
    )
}
