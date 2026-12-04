//! The resolved stacks one drivers pass lends out and takes back.

use std::collections::HashMap;

use super::*;

#[derive(Default)]
pub(super) struct ArenaPool {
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

impl ArenaPool {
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
