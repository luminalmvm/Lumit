//! The resolved stacks one drivers pass lends out and takes back.

use std::collections::HashMap;

use super::*;

#[derive(Default)]
pub(super) struct ArenaPool<'a> {
    settled: Option<&'a Settled>,
    pub(super) arenas: Vec<ResolvedStack>,
    answered: HashMap<(Uuid, ParamId, u64), Option<Value>>,
    #[cfg(test)]
    pub(super) allocations: usize,
    #[cfg(test)]
    pub(super) reuses: usize,
    #[cfg(test)]
    pub(super) high_water: usize,
}

impl Eval<'_> {
    pub(super) fn settled(&self) -> Option<&Settled> {
        self.arenas.borrow().settled
    }

    pub(super) fn output(&self, node: Uuid, port: &str, t: f64, depth: u32) -> Option<Value> {
        let key = (node, ParamId::new(port), t.to_bits());
        if let Some(known) = self.arenas.borrow().answered.get(&key) {
            return *known;
        }
        if depth >= MAX_DEPTH || self.budget.get() == 0 {
            return None;
        }
        self.budget.set(self.budget.get() - 1);
        let found = self.computed(node, port, t, depth);
        self.arenas.borrow_mut().answered.insert(key, found);
        found
    }
}

/// Every driver's own rows at one time, read once for all of a stream's points.
pub(crate) struct Settled {
    t: f64,
    bags: Vec<(Uuid, ResolvedStack)>,
}

impl Settled {
    pub(crate) fn new(graph: &LayerGraph, t: f64, context: &Arc<ExpressionContext>) -> Self {
        let bags = graph.nodes.iter().filter_map(|inst| {
            let def = super::super::catalogue::BUILTIN_DEFS.get(&inst.effect.match_name)?;
            let mut bag = ResolvedStack::new();
            resolve_into_arena(
                def,
                inst,
                NodeRef::Driver(inst.id),
                t,
                0.0,
                1.0,
                &MarkerContext::NONE,
                &mut bag,
                Arc::clone(context),
                ResolvedDrivers::NONE,
            );
            Some((inst.id, bag))
        });
        Self {
            t,
            bags: bags.collect(),
        }
    }

    pub(super) fn bag(&self, node: Uuid, t: f64) -> Option<&ResolvedStack> {
        let (_, bag) = self.bags.iter().find(|(id, _)| *id == node)?;
        (self.t.to_bits() == t.to_bits()).then_some(bag)
    }
}

impl<'a> ArenaPool<'a> {
    pub(super) fn over(settled: Option<&'a Settled>) -> Self {
        Self {
            settled,
            ..Self::default()
        }
    }

    #[cfg(test)]
    pub(super) fn checked_out(&mut self, reused: bool) {
        if reused {
            self.reuses += 1;
        } else {
            self.allocations += 1;
        }
    }

    #[cfg(not(test))]
    pub(super) fn checked_out(&mut self, _reused: bool) {}

    #[cfg(test)]
    pub(super) fn returned(&mut self) {
        self.high_water = self.high_water.max(self.arenas.len());
    }

    #[cfg(not(test))]
    pub(super) fn returned(&mut self) {}
}
