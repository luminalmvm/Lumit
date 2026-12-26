use super::{Glide, MixPlan, MixWork, NodeState, SCRATCH_FRAMES};
use crate::meter::MeterAcc;
use crate::Shared;

pub(super) struct Buffers {
    pub scratch: Box<[f32]>,
    pub play: Box<[bool]>,
    pub nodes: Box<[NodeState]>,
    pub spare: Box<[NodeState]>,
    pub sends: Box<[Glide]>,
    pub spare_sends: Box<[Glide]>,
    meters: Box<[MeterAcc]>,
}

#[derive(Clone, Copy, PartialEq)]
struct Capacity {
    nodes: usize,
    sends: usize,
}

impl Default for Capacity {
    fn default() -> Self {
        Self { nodes: 8, sends: 8 }
    }
}

impl Capacity {
    fn fits(self, plan: &MixPlan) -> bool {
        self.nodes >= plan.nodes.len() && self.sends >= plan.live.send_count()
    }

    fn grow(self, plan: &MixPlan) -> Self {
        Self {
            nodes: self.nodes.max(plan.nodes.len().next_power_of_two()),
            sends: self.sends.max(plan.live.send_count().next_power_of_two()),
        }
    }
}

impl Buffers {
    fn new(size: Capacity) -> Self {
        Self {
            scratch: Box::default(),
            play: vec![false; size.nodes].into_boxed_slice(),
            nodes: vec![NodeState::default(); size.nodes].into_boxed_slice(),
            spare: vec![NodeState::default(); size.nodes].into_boxed_slice(),
            sends: vec![Glide::default(); size.sends].into_boxed_slice(),
            spare_sends: vec![Glide::default(); size.sends].into_boxed_slice(),
            meters: vec![MeterAcc::default(); size.nodes + 1].into_boxed_slice(),
        }
    }

    pub(super) fn allocate(&mut self, nodes: usize) {
        let len = nodes * SCRATCH_FRAMES * 2;
        if self.scratch.len() < len {
            self.scratch = vec![0.0; len].into_boxed_slice();
        }
    }

    fn capacity(&self) -> Capacity {
        Capacity {
            nodes: self.nodes.len(),
            sends: self.sends.len(),
        }
    }

    fn replace(&mut self, next: &mut Self) {
        next.nodes[..self.nodes.len()].copy_from_slice(&self.nodes);
        next.sends[..self.sends.len()].copy_from_slice(&self.sends);
        std::mem::swap(self, next);
    }
}

impl Default for Buffers {
    fn default() -> Self {
        Self::new(Capacity::default())
    }
}

#[derive(Default)]
pub(crate) struct Pool {
    capacity: Capacity,
    next: Option<Buffers>,
    fade: Option<Buffers>,
}

impl Shared {
    pub(crate) fn reserve(&self, plan: &MixPlan) {
        loop {
            let old = self.buffers.lock().capacity;
            if old.fits(plan) {
                return;
            }
            let size = old.grow(plan);
            let mut next = Buffers::new(size);
            next.allocate(size.nodes);
            let mut fade = Buffers::new(size);
            fade.allocate(size.nodes);
            self.meters.reserve(size.nodes);
            let mut pool = self.buffers.lock();
            if pool.capacity == old {
                pool.capacity = size;
                pool.next = Some(next);
                pool.fade = Some(fade);
                return;
            }
        }
    }
}

impl MixWork {
    pub fn prepare(&mut self, plan: &MixPlan) {
        let current = self.buffers.capacity();
        if !current.fits(plan) {
            let mut next = Buffers::new(current.grow(plan));
            next.scratch = std::mem::take(&mut self.buffers.scratch);
            self.buffers.replace(&mut next);
        }
        self.buffers.allocate(plan.nodes.len());
    }

    pub(crate) fn borrow_inputs(&mut self, plan: &MixPlan, pool: &mut Vec<Box<[f32]>>) {
        self.buffers.scratch = pool.pop().unwrap_or_default();
        self.prepare(plan);
    }

    pub(crate) fn return_inputs(&mut self, pool: &mut Vec<Box<[f32]>>) {
        pool.push(std::mem::take(&mut self.buffers.scratch));
    }

    pub(crate) fn prepare_fade(&mut self, shared: &Shared, plan: &MixPlan) -> bool {
        if self.buffers.capacity().fits(plan) {
            return true;
        }
        let Some(mut pool) = shared.buffers.try_lock() else {
            return false;
        };
        let Some(fade) = pool.fade.as_mut().filter(|b| b.capacity().fits(plan)) else {
            return false;
        };
        self.buffers.replace(fade);
        true
    }

    pub(crate) fn start_meters(
        &mut self,
        shared: &Shared,
        plan: &MixPlan,
    ) -> Option<Box<[MeterAcc]>> {
        if !self.buffers.capacity().fits(plan) {
            let mut pool = shared.buffers.try_lock()?;
            let next = pool.next.as_mut()?;
            if !next.capacity().fits(plan) {
                return None;
            }
            self.buffers.replace(next);
        }
        let mut meters = std::mem::take(&mut self.buffers.meters);
        meters[..=plan.nodes.len()].fill(MeterAcc::default());
        Some(meters)
    }

    pub(crate) fn end_meters(&mut self, shared: &Shared, nodes: usize, meters: Box<[MeterAcc]>) {
        shared.meters.publish(&meters, nodes);
        self.buffers.meters = meters;
    }
}
