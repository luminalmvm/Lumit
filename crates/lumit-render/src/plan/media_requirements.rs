use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use lumit_core::model::{Composition, Document, EffectInstance, LayerKind};
use uuid::Uuid;

pub(super) struct MediaRequirements<'a> {
    document: &'a Document,
    pictures: bool,
    needs_decode: RefCell<HashMap<Uuid, bool>>,
    within: Cell<usize>,
}

impl<'a> MediaRequirements<'a> {
    pub(super) fn new(document: &'a Document, pictures: bool) -> Self {
        Self {
            document,
            pictures,
            needs_decode: RefCell::new(HashMap::new()),
            within: Cell::new(0),
        }
    }

    pub(super) fn needs_decode(&self, document: &Document, comp: &Composition) -> bool {
        if !std::ptr::eq(document, self.document)
            || !document
                .comp(comp.id)
                .is_some_and(|own| std::ptr::eq(own, comp))
        {
            return true;
        }
        if let Some(&answer) = self.needs_decode.borrow().get(&comp.id) {
            return answer;
        }
        let within = self.within.get();
        if within >= lumit_core::nesting::MOST_NESTED {
            return true;
        }
        self.within.set(within + 1);
        self.needs_decode.borrow_mut().insert(comp.id, true);
        let needs_decode = comp.graph.is_some()
            || comp
                .groups
                .iter()
                .any(|g| g.effects.iter().any(graph_effect))
            || comp.layers.iter().any(|layer| {
                layer.graph_inputs.is_some()
                    || lumit_core::model_material::and_effects(layer).any(graph_effect)
                    || self.pictures && layer.effects.iter().any(custom_shader)
                    || match layer.kind {
                        LayerKind::Shape { .. } => self.pictures,
                        LayerKind::Footage { .. } | LayerKind::Sequence { .. } => true,
                        LayerKind::Precomp { comp } => document
                            .comp(comp)
                            .is_some_and(|nested| self.needs_decode(document, nested)),
                        _ => false,
                    }
            });
        self.within.set(within);
        self.needs_decode.borrow_mut().insert(comp.id, needs_decode);
        needs_decode
    }
}

fn graph_effect(effect: &EffectInstance) -> bool {
    effect.enabled && effect.effect.match_name == lumit_core::comp_graph::NODE_GRAPH
}

fn custom_shader(effect: &EffectInstance) -> bool {
    effect.enabled && effect.effect.match_name == "custom_shader"
}
