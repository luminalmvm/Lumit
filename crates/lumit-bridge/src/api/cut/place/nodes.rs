use super::super::*;
use lumit_core::comp_graph::{CompGraph, GraphEdge, GraphInput, GraphNode, InputKind, NODE_GRAPH};
use lumit_core::fx::effects::node_graph;
use lumit_core::model::EffectInstance;

fn instance(
    graph_id: Uuid,
    graph: &CompGraph,
    width: f64,
    height: f64,
) -> Result<EffectInstance, BridgeError> {
    let mut fx = lumit_core::fx::builtins::instantiate_for_raster(NODE_GRAPH, width, height)
        .ok_or(BridgeError::UnknownEffectName)?;
    node_graph::bind(&mut fx, graph_id, graph);
    Ok(fx)
}

impl LayerReference {
    #[frb(sync)]
    pub fn apply_node_graph(
        &self,
        graph: &CompositionReference,
        clip: Option<Uuid>,
    ) -> Result<(), BridgeError> {
        self.insert_node_graph(graph, clip, None, None)
    }

    #[frb(sync)]
    pub fn insert_node_graph(
        &self,
        graph: &CompositionReference,
        clip: Option<Uuid>,
        before: Option<Uuid>,
        at: Option<[f64; 2]>,
    ) -> Result<(), BridgeError> {
        let clip = clip.or(self.graph_clip);
        if graph.id() == self.comp_id() || graph.project_id() != self.project_id() {
            return Err(BridgeError::InvalidComp);
        }
        let doc = self.document()?;
        let source = doc
            .comp(graph.id())
            .and_then(|c| c.graph.as_ref())
            .ok_or(BridgeError::InvalidComp)?;
        let host = doc.comp(self.comp_id()).ok_or(BridgeError::InvalidComp)?;
        let (w, h) = match clip {
            Some(id) => self.clip_picture_size(id)?,
            None => (f64::from(host.width), f64::from(host.height)),
        };
        let fx = instance(graph.id(), source, w, h)?;
        let owner = Self {
            graph_clip: clip,
            ..self.clone()
        };
        let mut layer = owner.graph_subject()?;
        let index = match before {
            Some(id) => layer
                .effects
                .iter()
                .position(|e| e.id == id)
                .ok_or(BridgeError::StaleEffectStack)?,
            None => layer.effects.len(),
        };
        if let Some(position) = at {
            if !position.iter().all(|v| v.is_finite()) {
                return Err(BridgeError::InvalidEffect);
            }
            layer
                .graph
                .layout
                .push((lumit_core::graph::NodeRef::Effect(fx.id), position));
        }
        layer.effects.insert(index, fx);
        owner.commit_graph_edit(&doc, layer, Vec::new())
    }
}

impl CompositionReference {
    #[frb(sync)]
    pub fn cut_add_node_graph(
        &self,
        clip: Uuid,
        name: String,
    ) -> Result<Option<CompositionReference>, BridgeError> {
        let mut added = None;
        let result = cut(self, |mut edit| {
            let (r, c) = edit.find(clip)?;
            if edit.rows[r].locked {
                return Err(BridgeCutResult::Locked.into());
            }
            let row = LayerReference::new(self.project_id(), self.id(), edit.rows[r].id);
            let placement = &mut edit.rows[r].clips[c];
            let (width, height) = row.clip_picture_size(clip)?;
            let settings = BridgeCompSettings {
                width: width as u32,
                height: height as u32,
                ..self.get_settings()?
            };
            let mut graph = CompGraph::new_with_output();
            let out = graph.nodes.first().ok_or(BridgeError::InvalidComp)?.id();
            let input = Uuid::now_v7();
            graph.nodes.insert(
                0,
                GraphNode::Input {
                    id: input,
                    input: GraphInput {
                        id: "picture".into(),
                        label: if placement.source == ClipSource::Adjustment {
                            "Picture below"
                        } else {
                            "Picture"
                        }
                        .into(),
                        kind: InputKind::Picture,
                        default: [0.0; 4],
                        min: 0.0,
                        max: 1.0,
                        unit: lumit_core::fx::params::Unit::Raw,
                        preview: (placement.source != ClipSource::Adjustment)
                            .then(|| placement.source.id()),
                    },
                },
            );
            graph.layout.insert(0, (input, [160.0, 500.0]));
            graph.edges.push(GraphEdge {
                from: input,
                from_port: "output".into(),
                to: out,
                to_port: "input".into(),
            });
            let doc = self.document()?;
            let (id, ops) =
                ProjectReference::new_comp_ops(&doc, name, Some(settings), Some(graph.clone()))?;
            placement.effects.push(instance(id, &graph, width, height)?);
            edit.first = ops;
            added = Some(CompositionReference::new(self.project_id(), id));
            edit.commit()
        })?;
        Ok(added.filter(|_| result == BridgeCutResult::Done))
    }
}
