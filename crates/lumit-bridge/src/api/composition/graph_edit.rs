use super::*;
use crate::api::layer::InstanceHome;
use crate::api::project::ProjectReference;
use crate::graph_body;
use lumit_core::comp_graph::GraphNode;
use lumit_core::fx::effects::node_graph;
use lumit_core::model::{Document, EffectInstance, Layer};
use lumit_core::ops::Op;

impl LayerReference {
    #[frb(ignore)]
    pub(crate) fn commit_graph_edit(
        &self,
        doc: &Arc<Document>,
        layer: Layer,
        mut ops: Vec<Op>,
    ) -> Result<(), BridgeError> {
        let home = self
            .graph_clip
            .map_or(InstanceHome::Effects, InstanceHome::Clip);
        let mut graph = Some(layer.graph);
        let clip_graph = if self.graph_clip.is_some() {
            graph.take()
        } else {
            None
        };
        let (op, _) = self
            .stack_change(doc, home, clip_graph, |stack| {
                *stack = layer.effects;
                Ok(())
            })?
            .ok_or(BridgeError::StaleEffectStack)?;
        ops.push(op);
        if let Some(graph) = graph {
            ops.push(Op::SetLayerGraph {
                comp: self.comp_id,
                layer: self.layer_id,
                graph: Box::new(graph),
            });
        }
        self.commit_stack(doc, Op::Batch { ops })
    }
}

fn detach(doc: &Document, fx: &mut EffectInstance) -> Result<(Uuid, Vec<Op>), BridgeError> {
    let source = node_graph::comp_of(fx).ok_or(BridgeError::InvalidEffect)?;
    let graph = doc
        .comp(source)
        .and_then(|c| c.graph.as_ref())
        .ok_or(BridgeError::InvalidComp)?;
    let (copy, ops) = super::duplicate::ops(doc, source, false)?;
    node_graph::bind(fx, copy, graph);
    Ok((copy, ops))
}

impl CompositionReference {
    #[frb(ignore)]
    fn graph_owner(&self, layer: &LayerReference) -> Result<Layer, BridgeError> {
        if layer.project_id != self.project || layer.comp_id != self.id {
            return Err(BridgeError::InvalidLayer);
        }
        layer.graph_subject()
    }

    #[frb(ignore)]
    fn commit_graph_ops(&self, doc: &Arc<Document>, ops: Vec<Op>) -> Result<(), BridgeError> {
        let project = self.project()?;
        let state = project.write().map_err(|_| BridgeError::WriteFailed)?;
        if !state
            .store
            .commit_if_current(doc, Op::Batch { ops })
            .map_err(BridgeError::OpError)?
        {
            return Err(BridgeError::StaleEffectStack);
        }
        Ok(())
    }

    #[frb(sync)]
    pub fn make_graph_independent(
        &self,
        layer: Option<LayerReference>,
        effect: Uuid,
    ) -> Result<CompositionReference, BridgeError> {
        let doc = self.document()?;
        let copy = if let Some(owner) = layer {
            let mut subject = self.graph_owner(&owner)?;
            let fx = subject
                .effects
                .iter_mut()
                .find(|f| f.id == effect)
                .ok_or(BridgeError::InvalidEffect)?;
            let (id, ops) = detach(&doc, fx)?;
            owner.commit_graph_edit(&doc, subject, ops)?;
            id
        } else {
            let mut graph = self.graph_of(&doc)?.clone();
            let Some(GraphNode::Fx(fx)) = graph.nodes.iter_mut().find(|n| n.id() == effect) else {
                return Err(BridgeError::InvalidEffect);
            };
            let (id, mut ops) = detach(&doc, fx)?;
            ops.push(Op::SetCompGraph {
                comp: self.id,
                graph: Box::new(graph),
            });
            self.commit_graph_ops(&doc, ops)?;
            id
        };
        Ok(Self::new(self.project, copy))
    }

    #[frb(sync)]
    pub fn expand_graph_instance(
        &self,
        layer: Option<LayerReference>,
        effect: Uuid,
        grouped: bool,
        x: f64,
        y: f64,
    ) -> Result<Vec<Uuid>, BridgeError> {
        if !x.is_finite() || !y.is_finite() {
            return Err(BridgeError::InvalidEffect);
        }
        let doc = self.document()?;
        let at = [x, y];
        if let Some(owner) = layer {
            let mut subject = self.graph_owner(&owner)?;
            let ids = graph_body::into_stack(&doc, &mut subject, effect, grouped, at)?;
            owner.commit_graph_edit(&doc, subject, Vec::new())?;
            Ok(ids)
        } else {
            let mut graph = self.graph_of(&doc)?.clone();
            let ids = graph_body::into_graph(&doc, &mut graph, effect, grouped, at)?;
            self.commit_graph_ops(
                &doc,
                vec![Op::SetCompGraph {
                    comp: self.id,
                    graph: Box::new(graph),
                }],
            )?;
            Ok(ids)
        }
    }

    #[frb(sync)]
    pub fn save_graph_selection(
        &self,
        nodes: Vec<Uuid>,
        name: String,
    ) -> Result<CompositionReference, BridgeError> {
        let doc = self.document()?;
        let graph = graph_body::selection(&doc, self.graph_of(&doc)?, &nodes, &name)?;
        let (id, ops) =
            ProjectReference::new_comp_ops(&doc, name, Some(self.get_settings()?), Some(graph))?;
        self.commit_graph_ops(&doc, ops)?;
        Ok(Self::new(self.project, id))
    }
}
