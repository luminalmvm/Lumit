use super::*;

impl LayerReference {
    #[frb(sync)]
    pub fn promote_node_group(
        &self,
        nodes: Vec<crate::api::graph::BridgeNodeRef>,
        name: String,
    ) -> Result<crate::api::composition::CompositionReference, BridgeError> {
        use crate::api::{composition::CompositionReference, project::ProjectReference};
        use lumit_core::comp_graph::{CompGraph, GraphEdge, GraphInput, GraphNode, InputKind};
        use lumit_core::graph::{InputRef, NodeRef, OutputRef};
        let doc = self.document()?;
        let source = self.graph_subject()?;
        let members: Vec<_> = nodes.into_iter().map(|n| n.core()).collect();
        let preset = lumit_core::preset::group_from_graph(
            &source.graph,
            &source.effects,
            &name,
            0,
            &members,
        );
        let added = lumit_core::preset::group_instantiated(&preset, [420.0, 360.0]);
        if added.effects.is_empty()
            || added.effects.iter().any(|fx| {
                lumit_core::sequence::effect_stack::is_intrinsic(fx)
                    || !lumit_core::comp_graph::offered_in_graph(&fx.effect.match_name)
            })
        {
            return Err(BridgeError::InvalidEffect);
        }
        let mut graph = CompGraph::new_with_output();
        let output = graph.output_id().ok_or(BridgeError::InvalidComp)?;
        let input = Uuid::now_v7();
        graph.nodes.push(GraphNode::Input {
            id: input,
            input: GraphInput {
                id: "picture".into(),
                label: "Picture".into(),
                kind: InputKind::Picture,
                default: [0.0; 4],
                min: 0.0,
                max: 1.0,
                unit: lumit_core::fx::params::Unit::Raw,
                preview: None,
            },
        });
        let mut last = input;
        for fx in added.effects {
            graph.edges.push(GraphEdge {
                from: last,
                from_port: "output".into(),
                to: fx.id,
                to_port: "input".into(),
            });
            last = fx.id;
            graph.nodes.push(GraphNode::Fx(fx));
        }
        graph.edges.push(GraphEdge {
            from: last,
            from_port: "output".into(),
            to: output,
            to_port: "input".into(),
        });
        graph
            .nodes
            .extend(added.nodes.into_iter().map(GraphNode::Fx));
        let id = |node| match node {
            NodeRef::Effect(id) | NodeRef::Driver(id) => id,
            NodeRef::Source => input,
            NodeRef::Out => output,
        };
        graph.layout = added
            .layout
            .into_iter()
            .map(|(node, p)| (id(node), p))
            .collect();
        for edge in added.edges {
            let (from, from_port) = match edge.from {
                OutputRef::Driver { node, port } => (node, port),
                OutputRef::EffectData { effect, port } => (effect, port),
                OutputRef::EffectOutput { effect } => (effect, "output".into()),
                OutputRef::SourceMatte => (input, "output".into()),
                OutputRef::EffectKey { effect } => (effect, "key".into()),
            };
            let (to, to_port) = match edge.to {
                InputRef::Param { node, port } => (id(node), port),
                InputRef::Matte { effect } => (effect, "matte".into()),
            };
            graph.edges.push(GraphEdge {
                from,
                from_port,
                to,
                to_port,
            });
        }
        graph
            .validate(Some(&doc))
            .map_err(|_| BridgeError::InvalidEffect)?;
        let mut settings =
            CompositionReference::new(self.project_id, self.comp_id).get_settings()?;
        if let Some(clip) = self.graph_clip {
            let (w, h) = self.clip_picture_size(clip)?;
            settings.width = w as u32;
            settings.height = h as u32;
        }
        let (graph_id, ops) =
            ProjectReference::new_comp_ops(&doc, name, Some(settings), Some(graph))?;
        self.commit_stack(&doc, lumit_core::ops::Op::Batch { ops })?;
        Ok(CompositionReference::new(self.project_id, graph_id))
    }

    #[frb(ignore)]
    pub(crate) fn graph_subject(&self) -> Result<Layer, BridgeError> {
        let mut layer = self.item()?;
        if let Some(id) = self.graph_clip {
            let clip = crate::editorial_placement::find(&layer, id)?.into_owned();
            layer.start_offset.0 = layer
                .start_offset
                .0
                .checked_add(clip.place_start)
                .map_err(|_| BridgeError::InvalidTime)?;
            layer.graph = clip.graph.as_deref().cloned().unwrap_or_default();
            layer.effects = clip.effects.clone();
        }
        Ok(layer)
    }

    #[frb(ignore)]
    pub(crate) fn commit_graph(
        &self,
        graph: lumit_core::graph::LayerGraph,
        effects: Option<Vec<EffectInstance>>,
    ) -> Result<(), BridgeError> {
        let Some(id) = self.graph_clip else {
            return self.commit(lumit_core::ops::Op::SetLayerGraph {
                comp: self.comp_id,
                layer: self.layer_id,
                graph: Box::new(graph),
            });
        };
        let doc = self.document()?;
        let layer = doc
            .comp(self.comp_id)
            .and_then(|c| c.layers.iter().find(|l| l.id == self.layer_id))
            .ok_or(BridgeError::InvalidLayer)?;
        let lumit_core::model::LayerKind::Sequence { clips } = &layer.kind else {
            return Err(BridgeError::NotSequence);
        };
        let (index, current) = clips
            .iter()
            .enumerate()
            .find(|(_, c)| c.id == id)
            .ok_or(BridgeError::InvalidLayer)?;
        let mut clip = current.clone();
        if let Some(stack) = effects {
            Self::check_stack_additions(layer, &clip.effects, &stack)?;
            clip.effects = stack;
        }
        graph
            .validate(&clip.effects)
            .map_err(|_| BridgeError::InvalidEffect)?;
        clip.graph = (!graph.is_empty()).then(|| Box::new(graph));
        if *current == clip {
            return Ok(());
        }
        let edit = lumit_core::ops::sequence::Splice::one(clips, index, clip)
            .ok_or(BridgeError::InvalidEffect)?;
        self.commit_stack(
            &doc,
            lumit_core::ops::Op::SpliceSequence {
                comp: self.comp_id,
                layer: self.layer_id,
                edit,
            },
        )
    }

    /// This layer's whole driver graph in one crossing
    /// (docs/impl/node-graph.md §5) — every box the canvas draws with its
    /// sockets, plus the wiring the user edits.
    ///
    /// **One call, not one per node.** Fetched when the selection or the
    /// document changes and held in Dart; asking per node per rebuild is
    /// exactly the traffic the budget test forbids. The boxes are
    /// derived from the effect stack each time, so there is nothing stale to
    /// invalidate and nothing here to write back — see
    /// [`crate::api::graph::BridgeLayerGraph`].
    #[frb(sync)]
    pub fn get_graph(&self) -> Result<crate::api::graph::BridgeLayerGraph, BridgeError> {
        Ok(crate::api::graph::read_layer_graph(&self.graph_subject()?))
    }

    /// This layer's driver nodes as **staged copies**, exactly as
    /// [`Self::get_effects`] hands out the stack's.
    ///
    /// A driver's parameters ride the ordinary property path from here:
    /// `BridgeEffectInstance::get_value` / `set_value` stage a change and
    /// [`Self::set_graph`] is the commit, so keyframing, the stopwatch and
    /// every existing property control work on a driver row unchanged.
    #[frb(sync)]
    pub fn get_graph_drivers(&self) -> Result<Vec<BridgeEffectInstance>, BridgeError> {
        let layer = self.graph_subject()?;
        Ok(layer
            .graph
            .nodes
            .iter()
            .map(|d| BridgeEffectInstance::new(d.clone(), layer.start_offset.0))
            .collect())
    }

    /// A new driver of the built-in named `name`, **uncommitted**.
    ///
    /// The mirror of [`Self::add_effect`] for the other kind of box, split in
    /// two because adding a driver is rarely the whole gesture: the panel drops
    /// the node, auto-wires it, places it, and commits all of that as one
    /// [`Self::set_graph`] — one op, one undo step (docs/impl/node-graph.md §3).
    /// An unknown name is refused; nothing is written either way.
    #[frb(sync)]
    pub fn new_driver(&self, name: String) -> Result<BridgeEffectInstance, BridgeError> {
        let layer = self.graph_subject()?;
        let comp = self.composition()?;
        let mut instance = lumit_core::fx::builtins::instantiate_for_raster(
            &name,
            f64::from(comp.width),
            f64::from(comp.height),
        )
        .ok_or(BridgeError::UnknownEffectName)?;
        // A `self_default` layer reference starts pointed at the layer the node
        // is landing on — Audio level's Audio, on a footage layer, is
        // the sound of the thing you are wiring.
        lumit_core::fx::builtins::point_self_layer_params_at(&mut instance, self.layer_id);
        Ok(BridgeEffectInstance::new(instance, layer.start_offset.0))
    }

    /// Commit a whole graph: the staged driver nodes and the edited wiring, as
    /// one [`lumit_core::ops::Op::SetLayerGraph`].
    ///
    /// The whole-graph shape is deliberate and mirrors `SetLayerEffects`. Add a
    /// driver, remove one, connect, disconnect, drag a box, toggle exposure —
    /// each is one write and therefore one undo step, and a delete takes its
    /// wires with it inside the same commit rather than leaving a dangling one
    /// behind.
    ///
    /// Unlike [`Self::set_effects`] the node list may differ from the
    /// document's: this *is* the structural op for drivers, there being no
    /// per-node one to defer to.
    ///
    /// A graph that breaks one of the model's rules is **refused**, not
    /// degraded — a wire to a missing node or port, a type mismatch, a second
    /// wire on one socket, or a loop among the drivers. Each arrives as
    /// `OpError::InvalidGraph` carrying the engine's own calm sentence, and a
    /// refused write leaves the document exactly as it was.
    #[frb(sync)]
    pub fn set_graph(
        &self,
        drivers: Vec<BridgeEffectInstance>,
        wiring: crate::api::graph::BridgeGraphWiring,
    ) -> Result<(), BridgeError> {
        let nodes: Vec<EffectInstance> = drivers
            .iter()
            .map(BridgeEffectInstance::get_effects)
            .collect();
        let mut graph = crate::api::graph::wiring_into(wiring, nodes);
        graph.keep_canvas(self.graph_subject()?.graph);

        self.commit_graph(graph, None)
    }

    /// The notes on this layer's graph canvas.
    #[frb(sync)]
    pub fn get_graph_notes(&self) -> Result<Vec<crate::api::graph::BridgeGraphNote>, BridgeError> {
        Ok(self
            .graph_subject()?
            .graph
            .notes
            .iter()
            .map(crate::api::graph::BridgeGraphNote::read)
            .collect())
    }

    /// Replace the notes on this layer's graph canvas, as one undo step. A
    /// note is added, moved, reworded and deleted this way.
    #[frb(sync)]
    pub fn set_graph_notes(
        &self,
        notes: Vec<crate::api::graph::BridgeGraphNote>,
    ) -> Result<(), BridgeError> {
        let mut graph = self.graph_subject()?.graph;
        graph.notes = notes
            .into_iter()
            .map(crate::api::graph::BridgeGraphNote::core)
            .collect();
        self.commit_graph(graph, None)
    }

    /// The JSON text of a **node group** gathered from `nodes` — the
    /// mirror of `save_preset` for the graph canvas.
    ///
    /// The engine hands back the text and Dart chooses where it goes, exactly
    /// as an effect preset does: the engine never opens a file dialogue. What
    /// is saved is the drivers and the stack's effects among `nodes`, the
    /// wires with both ends inside the set, and where they sat relative to one
    /// another; a wire leaving the set is not saved, because it names
    /// something the group does not carry.
    #[frb(sync)]
    pub fn save_node_group(
        &self,
        name: String,
        colour: u32,
        nodes: Vec<crate::api::graph::BridgeNodeRef>,
    ) -> Result<String, BridgeError> {
        let layer = self.graph_subject()?;
        let members: Vec<lumit_core::graph::NodeRef> =
            nodes.into_iter().map(|n| n.core()).collect();
        let preset = lumit_core::preset::group_from_graph(
            &layer.graph,
            &layer.effects,
            &name,
            colour,
            &members,
        );
        lumit_core::preset::group_to_json(&preset).map_err(|_| BridgeError::InvalidEffect)
    }

    /// Insert a saved node group at canvas point `(x, y)` — **one commit**, so
    /// one undo step however many boxes and wires it carries.
    ///
    /// Every instance id is minted here, so dropping one group twice never
    /// makes two boxes share an instance. Unlike `new_driver` this is not
    /// staged: dropping a saved rig *is* the whole gesture, there being nothing
    /// left to decide once the spot is chosen.
    ///
    /// The effects a group carries join the end of this layer's stack, as an
    /// effect preset's do.
    #[frb(sync)]
    pub fn insert_node_group(&self, text: String, x: f64, y: f64) -> Result<(), BridgeError> {
        let preset =
            lumit_core::preset::group_from_json(&text).map_err(|_| BridgeError::InvalidEffect)?;
        let mut added = lumit_core::preset::group_instantiated(&preset, [x, y]);

        let layer = self.graph_subject()?;
        let mut graph = layer.graph.clone();
        graph.nodes.extend(added.nodes);
        graph.edges.extend(added.edges);
        graph.layout.extend(added.layout);
        graph.ties.extend(added.ties);
        graph.groups.push(added.group);
        graph.groups.extend(added.inner);
        self.migrate_in(
            &mut added.effects,
            &lumit_core::fx::builtins::wired_in(&graph),
        )?;
        let none_added = added.effects.is_empty();
        let mut effects = layer.effects.clone();
        effects.extend(added.effects);
        graph.prune_rows(&effects);
        if self.graph_clip.is_some() {
            return self.commit_graph(graph, Some(effects));
        }
        let graph = lumit_core::ops::Op::SetLayerGraph {
            comp: self.comp_id,
            layer: self.layer_id,
            graph: Box::new(graph),
        };
        // The stack first, so the wires have their boxes by the time the
        // graph is checked.
        let op = if none_added {
            graph
        } else {
            lumit_core::ops::Op::Batch {
                ops: vec![
                    lumit_core::fx::effects::particulate::rows::set_effects(
                        self.comp_id,
                        &layer,
                        effects,
                    ),
                    graph,
                ],
            }
        };

        let proj = self.project()?;
        let proj = proj.write().map_err(|_| BridgeError::WriteFailed)?;
        proj.store.commit(op).map_err(BridgeError::OpError)?;
        Ok(())
    }
}
