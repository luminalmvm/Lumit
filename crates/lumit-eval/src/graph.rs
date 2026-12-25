//! The evaluation graph: a composition lowered into an immutable DAG of typed
//! nodes (docs/06-RENDER-PIPELINE.md §1.1–§1.2). This module is the compiler
//! and its metadata pass — the graph *structure* and the pass-through folding;
//! the pixel pass that evaluates the graph on the GPU comes in a later slice.
//!
//! In plain terms: before rendering, Lumit turns a composition into a wiring
//! diagram — "decode this footage, retime it, mask it, place it, then blend it
//! over everything beneath it". A layer that does nothing at a stage (no masks,
//! no retime) simply has no node for that stage, so the renderer never spends
//! a moment on a no-op. Users never see this graph; it is rebuilt whenever the
//! document changes and every in-flight render keeps the graph it started with.

use lumit_core::model::{BlendMode, Composition, LayerKind};
use std::collections::HashMap;
use uuid::Uuid;

/// An index into an [`EvalGraph`]'s node list. Stable only within one graph.
pub type NodeId = usize;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SourceRef {
    Footage(Uuid),
    Solid(Uuid),
    Precomp(Uuid),
    Text,
    /// Vector art rasterised from the layer's own contents. Like Text,
    /// it has no asset behind it: the art *is* the layer.
    Shape,
    Sequence,
}

/// One typed node in the evaluation graph (docs/06 §1.1). The pixel pass gives
/// each kind its rendering behaviour; here they carry only the identity a
/// render and its cache key depend on.
#[derive(Debug, Clone, PartialEq)]
pub enum NodeKind {
    /// Fetch or rasterise a source at the resolved source time. Keyed by the
    /// source itself, not the layer, so two layers sharing a source share this
    /// node and its decode pipeline (docs/06 §1.1: no instance identity).
    Source { source: SourceRef },
    /// Frame-interpolation retime of a Footage source (present only when the
    /// layer carries a retime; otherwise folded away).
    Retime,
    /// The layer's mask stack gating its alpha (present only when non-empty).
    Masks { count: usize },
    /// Anchor, position, scale, rotation and opacity as one 4×4 transform.
    Transform { layer: Uuid },
    /// Blend the layer's output over the accumulated composite beneath it,
    /// applying its blend mode, track matte and opacity.
    Composite {
        layer: Uuid,
        blend: BlendMode,
        has_matte: bool,
    },
    /// An adjustment layer processing the composite beneath it: its effect
    /// stack (masks gate the region) is applied to the accumulator, and the
    /// result replaces it. Takes the accumulated composite as its input.
    Adjust { layer: Uuid },
    /// The composition's final pixels: the background with every layer
    /// composited onto it.
    CompOutput { comp: Uuid, width: u32, height: u32 },
}

/// A node and the ids of the nodes feeding it. A [`NodeKind::Composite`] takes
/// `[layer_top]` for the bottom-most layer, or `[layer_top, accumulator]` once
/// there is a composite beneath it.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub kind: NodeKind,
    pub inputs: Vec<NodeId>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EvalGraph {
    pub nodes: Vec<Node>,
    pub output: NodeId,
}

impl EvalGraph {
    fn push(&mut self, kind: NodeKind, inputs: Vec<NodeId>) -> NodeId {
        self.nodes.push(Node { kind, inputs });
        self.nodes.len() - 1
    }

    /// The node at `id`, or `None` if `id` is out of range. Node ids are only
    /// ever minted by [`EvalGraph::push`], so a valid id is always in range;
    /// the fallible signature keeps this off the panicking-index path that
    /// [14-ENGINEERING-RULES.md](../../../docs/14-ENGINEERING-RULES.md) §4 bans
    /// in engine crates.
    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(id)
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// True when the graph has no nodes (never happens after [`compile`], which
    /// always emits at least a [`NodeKind::CompOutput`]).
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn kinds(&self) -> impl Iterator<Item = &NodeKind> {
        self.nodes.iter().map(|n| &n.kind)
    }
}

/// Lower a composition into its evaluation graph (docs/06 §1.1). Layers
/// composite bottom-first (index 0 is the top of the stack); each visual layer
/// becomes the ordered chain source → [retime] → [masks] → transform, and a
/// composite node blends it over the accumulated result below. Pass-through
/// stages are folded away: a Footage layer with no retime gets no retime node,
/// a layer with no masks gets no masks node (docs/06 §1.1 identity folding).
/// Camera layers are viewpoints, not pixels, so they are never composited.
pub fn compile(comp: &Composition) -> EvalGraph {
    let mut g = EvalGraph {
        nodes: Vec::new(),
        output: 0,
    };
    let mut acc: Option<NodeId> = None;
    // Content-hash dedup of sources: two layers on the same footage/comp/solid
    // share one Source node (docs/06 §1.1). Keyed by the source, not the layer.
    let mut sources: HashMap<SourceRef, NodeId> = HashMap::new();
    for layer in comp.layers.iter().rev() {
        // An adjustment layer has no source of its own — it processes the
        // composite beneath it. With nothing below there is nothing to adjust.
        if layer.is_adjustment() {
            let Some(below) = acc else {
                continue;
            };
            let mut top = below;
            if !layer.masks.is_empty() {
                top = g.push(
                    NodeKind::Masks {
                        count: layer.masks.len(),
                    },
                    vec![top],
                );
            }
            acc = Some(g.push(NodeKind::Adjust { layer: layer.id }, vec![top]));
            continue;
        }
        let Some(source) = source_ref(&layer.kind) else {
            continue;
        };
        let mut top = if let Some(&id) = sources.get(&source) {
            id
        } else {
            let id = g.push(
                NodeKind::Source {
                    source: source.clone(),
                },
                vec![],
            );
            sources.insert(source, id);
            id
        };
        // Retime folds away unless the layer actually carries one. The map is
        // the layer's property, whatever the layer's kind.
        if layer.retime.is_some() {
            top = g.push(NodeKind::Retime, vec![top]);
        }
        if !layer.masks.is_empty() {
            top = g.push(
                NodeKind::Masks {
                    count: layer.masks.len(),
                },
                vec![top],
            );
        }
        top = g.push(NodeKind::Transform { layer: layer.id }, vec![top]);
        let inputs = match acc {
            Some(below) => vec![top, below],
            None => vec![top],
        };
        acc = Some(g.push(
            NodeKind::Composite {
                layer: layer.id,
                blend: layer.blend,
                has_matte: layer.matte.is_some(),
            },
            inputs,
        ));
    }
    let output = g.push(
        NodeKind::CompOutput {
            comp: comp.id,
            width: comp.width,
            height: comp.height,
        },
        acc.into_iter().collect(),
    );
    g.output = output;
    g
}

fn source_ref(kind: &LayerKind) -> Option<SourceRef> {
    Some(match kind {
        LayerKind::Footage { item, .. } => SourceRef::Footage(*item),
        LayerKind::Solid { def } => SourceRef::Solid(*def),
        LayerKind::Precomp { comp } => SourceRef::Precomp(*comp),
        LayerKind::Text { .. } => SourceRef::Text,
        LayerKind::Shape { .. } => SourceRef::Shape,
        LayerKind::Sequence { .. } => SourceRef::Sequence,
        // Four kinds have no source of their own. An Adjustment layer is
        // handled before this point (it wraps what is below it); a Camera, a
        // Light and a Null reach here and are dropped by the caller's
        // `continue` — a light is something other layers see, never a picture.
        // A Model layer joins them until the mesh pass draws it.
        LayerKind::Camera { .. }
        | LayerKind::Light { .. }
        | LayerKind::Model { .. }
        | LayerKind::Mesh { .. }
        | LayerKind::Adjustment
        | LayerKind::Null => return None,
    })
}
