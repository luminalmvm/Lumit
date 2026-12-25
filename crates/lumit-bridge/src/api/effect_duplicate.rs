//! Duplicate effects in place on their own layer.

use flutter_rust_bridge::frb;
use uuid::Uuid;

use crate::api::{layer::LayerReference, BridgeError};

impl LayerReference {
    /// Copy each of `effects` onto this layer, each copy right after its
    /// original, as one undo step. Answers the copies' ids, in stack order.
    ///
    /// The same copy a paste makes, keys left where they are: fresh ids, and
    /// any drivers feeding them come along with their wires.
    #[frb(sync)]
    pub fn duplicate_effects(&self, effects: Vec<Uuid>) -> Result<Vec<Uuid>, BridgeError> {
        let layer = self.graph_subject()?;
        let effects =
            lumit_core::fx::effects::particulate::systems::with_members(&layer.effects, &effects);
        let taken: Vec<_> = (layer.effects.iter())
            .filter(|e| effects.contains(&e.id))
            .cloned()
            .collect();
        if taken.is_empty()
            || effects
                .iter()
                .any(|id| !taken.iter().any(|fx| fx.id == *id))
            || taken
                .iter()
                .any(lumit_core::sequence::effect_stack::is_intrinsic)
        {
            return Err(BridgeError::InvalidEffect);
        }
        let ids: Vec<Uuid> = taken.iter().map(|e| e.id).collect();
        let wiring = lumit_core::preset::wiring_of(&layer.graph, &layer.effects, &ids);
        // Both come out in stack order, so the nth copy is the nth original's.
        let (mut copies, graph) = match &wiring {
            Some(wiring) => {
                let right = (layer.graph.layout.iter())
                    .map(|(_, xy)| xy[0])
                    .fold(f64::MIN, f64::max);
                let at = if right == f64::MIN {
                    0.0
                } else {
                    right + 240.0
                };
                let added = lumit_core::preset::group_instantiated(wiring, [at, 0.0]);
                let mut graph = layer.graph.clone();
                graph.nodes.extend(added.nodes);
                graph.edges.extend(added.edges);
                graph.layout.extend(added.layout);
                graph.ties.extend(added.ties);
                (added.effects, Some(graph))
            }
            None => {
                let fresh = taken.into_iter().map(|mut e| {
                    e.id = Uuid::now_v7();
                    e
                });
                (fresh.collect(), None)
            }
        };
        lumit_core::fx::effects::particulate::systems::name_copies(&layer.effects, &mut copies);
        let made: Vec<Uuid> = copies.iter().map(|e| e.id).collect();
        let mut copies = copies.into_iter();
        let mut stack = Vec::with_capacity(layer.effects.len() + made.len());
        let mut held = Vec::new();
        for (i, effect) in layer.effects.iter().enumerate() {
            stack.push(effect.clone());
            if ids.contains(&effect.id) {
                held.extend(copies.next());
            }
            if layer
                .effects
                .get(i + 1)
                .and_then(lumit_core::fx::effects::particulate::systems::part_of)
                .is_none()
            {
                stack.append(&mut held);
            }
        }
        if self.graph_clip.is_some() {
            let mut graph = graph.unwrap_or(layer.graph);
            graph.prune_rows(&stack);
            return self.commit_graph(graph, Some(stack)).map(|()| made);
        }
        let mut routes = layer.audio_routes.clone();
        for (old, copy) in ids.iter().zip(&made) {
            if let Some(source) = layer.audio_routes.sidechain_for(*old) {
                routes.set_sidechain(*copy, Some(source));
            }
        }
        let mut graph = graph;
        if let Some(graph) = &mut graph {
            graph.prune_rows(&stack);
        }
        let mut ops = vec![lumit_core::fx::effects::particulate::rows::set_effects(
            self.comp_id,
            &layer,
            stack,
        )];
        if let Some(graph) = graph {
            ops.push(lumit_core::ops::Op::SetLayerGraph {
                comp: self.comp_id,
                layer: self.layer_id,
                graph: Box::new(graph),
            });
        }
        if layer.audio_routes != routes {
            ops.push(lumit_core::ops::Op::SetLayerRoutes {
                comp: self.comp_id,
                layer: self.layer_id,
                routes,
            });
        }
        self.commit(lumit_core::ops::Op::Batch { ops })?;
        Ok(made)
    }

    #[frb(sync)]
    pub fn duplicate_clip_effects(
        &self,
        clip: Uuid,
        effects: Vec<Uuid>,
    ) -> Result<Vec<Uuid>, BridgeError> {
        Self {
            graph_clip: Some(clip),
            ..self.clone()
        }
        .duplicate_effects(effects)
    }
}
