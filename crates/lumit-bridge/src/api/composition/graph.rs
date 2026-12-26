use super::*;

impl CompositionReference {
    /// This composition's **node graph**, whole, in one crossing
    /// (docs/impl/node-graph-comp.md §4.1): every box the canvas draws with its
    /// sockets, plus the wiring the user edits.
    ///
    /// One call, not one per box, exactly as `LayerReference::get_graph` is:
    /// fetched when the selection or the document changes and held in Dart,
    /// never asked from a rebuild. The boxes are derived from the graph and the
    /// project each time, so there is nothing stale to invalidate and nothing
    /// there to write back.
    ///
    /// Refused on a composition that is not a node graph: it has layers
    /// instead, and the Timeline is where they are read.
    #[frb(sync)]
    pub fn get_node_graph(&self) -> Result<crate::api::comp_graph::BridgeCompGraph, BridgeError> {
        let doc = self.document()?;
        Ok(crate::api::comp_graph::read_comp_graph(
            self.project,
            &doc,
            self.graph_of(&doc)?,
        ))
    }

    /// This graph's **Fx boxes** as staged copies, exactly as
    /// [`Self::get_group_effects`] hands out a header's.
    ///
    /// Offset zero, a graph's clock being the comp's own, as a group header's
    /// is. A box's parameters ride the ordinary property path from here:
    /// `get_value` / `set_value` stage a change and [`Self::set_node_graph`] is
    /// the commit, so keyframing, the stopwatch and every existing control work
    /// on a box's row unchanged.
    #[frb(sync)]
    pub fn get_node_graph_instances(&self) -> Result<Vec<BridgeEffectInstance>, BridgeError> {
        let doc = self.document()?;
        Ok(self
            .graph_of(&doc)?
            .nodes
            .iter()
            .filter_map(|node| match node {
                lumit_core::comp_graph::GraphNode::Fx(instance) => Some(instance),
                _ => None,
            })
            .map(|instance| {
                // A nested graph's own rows are offered here, off the live
                // graph rather than off the copy the instance was made with
                // (§1.5), so a row added inside it appears the next time this
                // graph is read.
                BridgeEffectInstance::new(
                    crate::api::effect::with_live_inputs(instance, &doc).into_owned(),
                    lumit_core::time::Rational::ZERO,
                )
            })
            .collect())
    }

    /// A new box of the built-in named `name`, **uncommitted**.
    ///
    /// `LayerReference::new_driver`'s mirror for this canvas, and split from
    /// the commit for the same reason: the panel drops the box, auto-wires it,
    /// places it, and commits all of that as one [`Self::set_node_graph`], one
    /// op and one undo step.
    ///
    /// A Compositing entry and a driver are both fine here: **this is the
    /// graph's own door**, and they are what a graph is made of. `graph` names
    /// the composition a Node graph box applies, and is required for that one
    /// entry: a Node graph box with nothing bound would draw no sockets and
    /// render nothing.
    #[frb(sync)]
    pub fn new_graph_instance(
        &self,
        name: String,
        graph: Option<CompositionReference>,
    ) -> Result<BridgeEffectInstance, BridgeError> {
        let comp = self.composition()?;
        if comp.graph.is_none() {
            return Err(BridgeError::InvalidComp);
        }
        // Seeded at the graph's own size, because a few defaults are positions
        // and a fresh box should look like identity rather than dragging the
        // picture to a corner.
        let mut instance = lumit_core::fx::builtins::instantiate_for_raster(
            &name,
            f64::from(comp.width),
            f64::from(comp.height),
        )
        .ok_or(BridgeError::UnknownEffectName)?;
        if name == lumit_core::comp_graph::NODE_GRAPH {
            let inner = graph.ok_or(BridgeError::InvalidComp)?;
            if inner.project_id() != self.project_id() || inner.id == self.id {
                return Err(BridgeError::InvalidComp);
            }
            let doc = self.document()?;
            let bound = inner.graph_of(&doc)?;
            lumit_core::fx::effects::node_graph::bind(&mut instance, inner.id, bound);
        }
        Ok(BridgeEffectInstance::new(
            instance,
            lumit_core::time::Rational::ZERO,
        ))
    }

    /// Commit a whole graph: the staged Fx boxes and the edited wiring, as one
    /// [`lumit_core::ops::Op::SetCompGraph`].
    ///
    /// The whole-graph shape is `LayerReference::set_graph`'s and is deliberate.
    /// Add a box, remove one, wire, unwire, drag one, twirl one, name a group:
    /// each is one write and therefore one undo step, and a delete takes its
    /// wires with it inside the same commit rather than leaving a dangling one.
    ///
    /// A graph that breaks one of the model's rules is **refused**, not
    /// degraded: a wire to a missing box or socket, a mistyped wire, a second
    /// wire on one socket, a loop, no Output box or two. Each arrives as
    /// `OpError::InvalidGraph` carrying the engine's own calm sentence, and a
    /// refused write leaves the document exactly as it was.
    #[frb(sync)]
    pub fn set_node_graph(
        &self,
        instances: Vec<BridgeEffectInstance>,
        wiring: crate::api::comp_graph::BridgeCompWiring,
    ) -> Result<(), BridgeError> {
        let mut nodes: Vec<lumit_core::model::EffectInstance> = instances
            .iter()
            .map(BridgeEffectInstance::get_effects)
            .collect();
        // A plugin on a box answers an edit as one on a layer does.
        let doc = self.document()?;
        let before: Vec<lumit_core::model::EffectInstance> = self
            .graph_of(&doc)?
            .nodes
            .iter()
            .filter_map(|node| match node {
                lumit_core::comp_graph::GraphNode::Fx(instance) => Some(instance.clone()),
                _ => None,
            })
            .collect();
        crate::plugin_answers::settle(&before, &mut nodes);
        let mut graph = crate::api::comp_graph::wiring_into(wiring, nodes);
        let held = self.graph_of(&doc)?;
        graph.keep_canvas(held);
        graph.drop_lost(held, Some(&doc));
        graph
            .validate_where(Some(&doc), |edge| held.edges.contains(edge))
            .map_err(|why| BridgeError::OpError(why.into()))?;
        self.commit(lumit_core::ops::Op::SetCompGraph {
            comp: self.id,
            graph: Box::new(graph),
        })
    }

    /// The notes on this node graph's canvas.
    #[frb(sync)]
    pub fn get_node_graph_notes(
        &self,
    ) -> Result<Vec<crate::api::graph::BridgeGraphNote>, BridgeError> {
        let doc = self.document()?;
        Ok(self
            .graph_of(&doc)?
            .notes
            .iter()
            .map(crate::api::graph::BridgeGraphNote::read)
            .collect())
    }

    /// Replace the notes on this node graph's canvas, as one undo step.
    #[frb(sync)]
    pub fn set_node_graph_notes(
        &self,
        notes: Vec<crate::api::graph::BridgeGraphNote>,
    ) -> Result<(), BridgeError> {
        let doc = self.document()?;
        let mut graph = self.graph_of(&doc)?.clone();
        graph.notes = notes
            .into_iter()
            .map(crate::api::graph::BridgeGraphNote::core)
            .collect();
        self.commit(lumit_core::ops::Op::SetCompGraph {
            comp: self.id,
            graph: Box::new(graph),
        })
    }

    /// The JSON text of a **graph group** gathered from `nodes`, the node
    /// graph canvas's twin of `LayerReference::save_node_group`
    /// (docs/impl/node-graph-comp.md §5.8).
    ///
    /// The engine hands back the text and Dart chooses where it goes, exactly
    /// as an effect preset does: the engine never opens a file dialogue. What
    /// is saved is the boxes, the wires with both ends inside the set, and
    /// where they sat relative to one another. **The Output is never saved**:
    /// every graph has exactly one and it cannot be deleted, so a second one
    /// arriving with a group would be a graph the validator refuses.
    #[frb(sync)]
    pub fn save_graph_group(
        &self,
        name: String,
        colour: u32,
        nodes: Vec<Uuid>,
    ) -> Result<String, BridgeError> {
        let doc = self.document()?;
        let preset =
            lumit_core::preset::comp_group_from_graph(self.graph_of(&doc)?, &name, colour, &nodes);
        lumit_core::preset::comp_group_to_json(&preset).map_err(|_| BridgeError::InvalidEffect)
    }

    /// Insert a saved graph group at canvas point `(x, y)`: **one commit**, so
    /// one undo step however many boxes and wires it carries.
    ///
    /// Every node id is minted here, so dropping one group twice never makes
    /// two boxes share an id. The Output is left exactly as it was: a group
    /// carries none, and a hand-written file that does carry one is refused
    /// whole by [`lumit_core::ops::Op::SetCompGraph`] with its own calm sentence,
    /// which is the treatment every other bad graph gets.
    #[frb(sync)]
    pub fn insert_graph_group(&self, text: String, x: f64, y: f64) -> Result<(), BridgeError> {
        self.add_graph_group(&text, [x, y], true).map(|_| ())
    }

    /// Paste boxes copied with [`Self::save_graph_group`] at `(x, y)`, the
    /// canvas's Ctrl+V. The same insert as a saved group but with no group
    /// wash left behind, and the fresh ids come back so the canvas can pick
    /// what it pasted.
    #[frb(sync)]
    pub fn paste_graph_boxes(
        &self,
        text: String,
        x: f64,
        y: f64,
    ) -> Result<Vec<Uuid>, BridgeError> {
        self.add_graph_group(&text, [x, y], false)
    }

    /// Insert and paste share this: one commit, fresh ids, and the group only
    /// when it was asked for.
    #[frb(ignore)]
    fn add_graph_group(
        &self,
        text: &str,
        at: [f64; 2],
        named: bool,
    ) -> Result<Vec<Uuid>, BridgeError> {
        let preset = lumit_core::preset::comp_group_from_json(text)
            .map_err(|_| BridgeError::InvalidEffect)?;
        let mut added = lumit_core::preset::comp_group_instantiated(&preset, at);
        let ids = added.group.members.clone();

        let doc = self.document()?;
        let mut graph = self.graph_of(&doc)?.clone();
        // An Input's id is its parameter outside the graph, so a copy landing
        // beside its original takes the next free `_2`, as a new Input does.
        let mut taken: std::collections::HashSet<String> =
            graph.inputs().map(|i| i.id.clone()).collect();
        for node in &mut added.nodes {
            if let lumit_core::comp_graph::GraphNode::Input { id, input, .. } = node {
                if !taken.insert(input.id.clone()) {
                    let made: String = id.simple().to_string().chars().skip(24).collect();
                    let stem = input.id.split('_').next().unwrap_or_default();
                    input.id = format!("{stem}_{made}");
                    taken.insert(input.id.clone());
                }
            }
        }
        // A pasted box starts shut, as a box added any other way does. A saved
        // group lands at the pitch it was drawn at.
        graph.nodes.extend(added.nodes);
        graph.edges.extend(added.edges);
        graph.layout.extend(added.layout);
        graph.ties.extend(added.ties);
        if named {
            graph.groups.push(added.group);
            graph.groups.extend(added.inner);
        }
        // Boxes saved by an older Lumit are brought up to this one.
        if let Some(comp) = doc.comp(self.id) {
            let size = (f64::from(comp.width), f64::from(comp.height));
            lumit_core::fx::builtins::migrate_graph(&mut graph, size);
        }

        self.commit(lumit_core::ops::Op::SetCompGraph {
            comp: self.id,
            graph: Box::new(graph),
        })?;
        Ok(ids)
    }

    /// This composition's graph, or [`BridgeError::InvalidComp`] for a comp
    /// that is a layer stack: there is no graph on one to read or write.
    #[frb(ignore)]
    pub(crate) fn graph_of<'a>(
        &self,
        doc: &'a lumit_core::model::Document,
    ) -> Result<&'a lumit_core::comp_graph::CompGraph, BridgeError> {
        doc.comp(self.id)
            .and_then(|comp| comp.graph.as_ref())
            .ok_or(BridgeError::InvalidComp)
    }
}
