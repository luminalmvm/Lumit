//! Clone index: which copy a layer is being stamped as.
//!
//! **In plain terms.** Clone to points stamps one layer many times. Put this
//! on the layer being stamped, wire it into anything there, and each copy
//! reads its own number, so every copy can have a different radius, colour or
//! whatever a parameter can do.
//!
//! **It only counts inside Clone to points.** Anywhere else, the layer on its
//! own included, it reads the first copy of one, so the layer still draws.

use crate::comp_graph::GraphNode;
use crate::fx::effects::node_graph;
use crate::fx::{
    params::Value, points, registry::DriverCx, registry::EffectDef, registry::EffectMetadata,
    registry::Signature, schema::EffectSchema, schema::Port, schema::PortType,
};
use crate::graph::LayerGraph;
use crate::model::{Document, EffectInstance, Layer, LayerKind};
use crate::sequence::ClipSource;
use lumit_fx_macros::Effect;
use uuid::Uuid;

pub const MATCH_NAME: &str = "clone_index";

/// The dice Random rolls, kept off the numbers the points effects use.
const RANDOM_ATTR: u32 = 50;

#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "clone_index",
    label = "Clone index",
    version = 1,
    category = Drivers,
    cost = Trivial,
    roi = Exact,
    matte = false,
)]
pub struct CloneIndex {
    #[seed]
    pub seed: u32,
}

/// The port the copy's number leaves by, counted from 0.
pub const INDEX_PORT: &str = "index";
pub const COUNT_PORT: &str = "count";
/// The port the number as a fraction leaves by: 0 at the first copy, 1 at
/// the last.
pub const NORMALISED_PORT: &str = "normalised";
/// The port the copy's own roll leaves by, 0 up to 1.
pub const RANDOM_PORT: &str = "random";

#[must_use]
pub fn present(graph: &LayerGraph) -> bool {
    graph
        .nodes
        .iter()
        .any(|n| n.enabled && reads_copy(&n.effect.match_name))
}

/// Whether a driver reads which copy it is in: Clone index, and the Siceliot
/// drivers, which give each copy its own value.
pub fn reads_copy(match_name: &str) -> bool {
    match_name == MATCH_NAME || super::siceliot::MATCH_NAMES.contains(&match_name)
}

/// Whether a Clone index that is switched on is anywhere a render of `layer`
/// evaluates drivers: its own graph, the layers of a precomp or a clip's comp it
/// shows and the comps inside that, and a node graph it or one of those layers shows or
/// applies. Clone to points asks this to decide whether a layer needs a
/// render per copy.
///
/// Each composition is looked in once, so comps that show each other stop.
#[must_use]
pub fn reaches(doc: &Document, layer: &Layer) -> bool {
    let mut inside = Vec::new();
    if in_layer(layer, &mut inside) {
        return true;
    }
    let mut next = 0;
    while let Some(&id) = inside.get(next) {
        if in_comp(doc, id, &mut inside) {
            return true;
        }
        next += 1;
    }
    false
}

fn in_layer(layer: &Layer, inside: &mut Vec<Uuid>) -> bool {
    match &layer.kind {
        LayerKind::Precomp { comp } => look_in(*comp, inside),
        LayerKind::Sequence { clips } => {
            for clip in clips {
                if let ClipSource::Comp(comp) = clip.source {
                    look_in(comp, inside);
                }
            }
        }
        _ => {}
    }
    applied(&layer.effects, inside);
    present(&layer.graph)
}

fn applied(effects: &[EffectInstance], inside: &mut Vec<Uuid>) {
    for effect in effects.iter().filter(|e| e.enabled) {
        if let Some(comp) = node_graph::comp_of(effect) {
            look_in(comp, inside);
        }
    }
}

fn look_in(comp: Uuid, inside: &mut Vec<Uuid>) {
    if !inside.contains(&comp) {
        inside.push(comp);
    }
}

fn in_comp(doc: &Document, id: Uuid, inside: &mut Vec<Uuid>) -> bool {
    let Some(comp) = doc.comp(id) else {
        return false;
    };
    if comp.layers.iter().any(|l| in_layer(l, inside)) {
        return true;
    }
    // A node graph comp's drivers are boxes of its own, and it may read or
    // apply other comps.
    comp.graph.as_ref().is_some_and(|graph| {
        graph.nodes.iter().any(|node| match node {
            GraphNode::Fx(inst) => {
                applied(std::slice::from_ref(inst), inside);
                inst.enabled && reads_copy(&inst.effect.match_name)
            }
            GraphNode::Read { item, .. } => {
                look_in(*item, inside);
                false
            }
            _ => false,
        })
    })
}

pub struct CloneIndexDef;

impl EffectDef for CloneIndexDef {
    fn schema(&self) -> &'static EffectSchema {
        &<CloneIndex as EffectMetadata>::SCHEMA
    }

    fn is_image_op(&self) -> bool {
        false
    }

    fn signature(&self) -> Signature {
        const PORTS: &[Port] = &[
            Port::new(INDEX_PORT, "Index", PortType::Number),
            Port::new(COUNT_PORT, "Count", PortType::Number),
            Port::new(NORMALISED_PORT, "Normalised", PortType::Number),
            Port::new(RANDOM_PORT, "Random", PortType::Number),
        ];
        Signature::Data {
            inputs: &[],
            outputs: PORTS,
        }
    }

    fn eval_driver(&self, cx: &DriverCx<'_>, push: &mut dyn FnMut(&'static str, Value)) {
        let (index, count) = cx.clone;
        let seed = CloneIndex::read(cx.params).seed;
        push(INDEX_PORT, Value::Float(index as f32));
        push(COUNT_PORT, Value::Float(count as f32));
        // One copy has no last to be 1 at, so it reads 0.
        let last = count.saturating_sub(1).max(1);
        push(NORMALISED_PORT, Value::Float(index as f32 / last as f32));
        push(
            RANDOM_PORT,
            Value::Float(points::closed::draw(seed, u64::from(index), RANDOM_ATTR)),
        );
    }
}
