use super::{comp_walk, rebuilt_as_itself, Walk};
use crate::cache::{InputPlan, NestedKeyer};
use crate::decode::CompLayerPixels;
use crate::draw::CompLayerDraw;
use lumit_core::model::{Composition, Document, Layer};
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

pub(super) fn driven_inputs(src: &Layer) -> bool {
    use lumit_core::graph::{InputRef, NodeRef};
    src.graph_inputs.as_ref().is_some_and(|inst| {
        src.graph.edges.iter().any(|e| {
            matches!(&e.to, InputRef::Param { node: NodeRef::Effect(id), .. } if *id == inst.id)
        })
    })
}

pub(super) fn without_guides(comp: &Composition) -> Option<Composition> {
    (comp.layers.iter()).find(|l| l.switches.guide)?;
    let mut comp = comp.clone();
    for layer in comp.layers.iter_mut().filter(|l| l.switches.guide) {
        (layer.switches.visible, layer.switches.solo) = (false, false);
    }
    Some(comp)
}

pub(super) fn input(
    doc: &Arc<Document>,
    (src, nested): (&Layer, &Composition),
    (slt, frame_slt): (f64, f64),
    pixels_by_layer: &HashMap<Uuid, &CompLayerPixels>,
    visited: &[Uuid],
    (rebuild_keys, group): (Option<&dyn NestedKeyer>, Option<u64>),
    with: Walk<'_>,
) -> (Arc<Vec<CompLayerDraw>>, Option<u128>) {
    let named = rebuild_keys.filter(|_| {
        !(with.rebuild || with.apart)
            || rebuilt_as_itself(doc, nested, slt, frame_slt, pixels_by_layer, (0, false))
    });

    let key = named.filter(|_| !driven_inputs(src)).and_then(|k| {
        let inputs = src
            .graph_inputs
            .as_ref()
            .filter(|i| lumit_core::fx::effects::template::comp_of(i).is_none());
        k.draw_key(
            doc,
            nested,
            slt,
            inputs,
            (group?, frame_slt, with.magnified),
        )
    });
    let mut path = visited.to_vec();
    path.push(nested.id);
    let known = key.and_then(|picture| {
        let plans = named?.input_plans(doc)?;
        Some((
            plans,
            InputPlan {
                picture,
                path: path.clone(),
                time: slt.to_bits(),
                frame: frame_slt.to_bits(),
                scale: with.magnified.to_bits(),
                rebuild: with.rebuild,
                apart: with.apart,
                shifted: with.shifted,
            },
        ))
    });
    let mut build = || {
        Arc::new(comp_walk(
            doc,
            nested,
            slt,
            frame_slt,
            pixels_by_layer,
            &mut path,
            rebuild_keys,
            false,
            with,
            None,
        ))
    };
    let draws = match known {
        Some((plans, id)) => plans.prepare(id, build),
        None => build(),
    };
    (draws, key)
}
