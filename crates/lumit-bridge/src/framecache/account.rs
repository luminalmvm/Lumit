use std::sync::Arc;

use lumit_budget::{Ledger, Reservation, Tier};

#[derive(Default)]
pub(super) struct Account {
    ledger: Option<Arc<Ledger>>,
    held: Option<Reservation>,
}

impl Account {
    pub(super) fn takes(&self, used: usize, incoming: usize) -> bool {
        let Some(ledger) = &self.ledger else {
            return true;
        };
        let held = self.held.as_ref().map_or(0, Reservation::bytes);
        let wanted = (used.saturating_add(incoming) as u64).saturating_sub(held);
        wanted <= ledger.spare(Tier::Ram)
    }

    pub(super) fn resync(&mut self, used: usize) {
        let Some(ledger) = &self.ledger else {
            return;
        };
        let want = used as u64;
        let have = self.held.as_ref().map_or(0, Reservation::bytes);
        if want <= have {
            match self.held.as_mut() {
                Some(held) if want > 0 => held.shrink_to(want),
                _ => self.held = None,
            }
            return;
        }
        let Some(more) = ledger.try_reserve(Tier::Ram, want - have) else {
            return;
        };
        match self.held.as_mut() {
            Some(held) => {
                if let Err(more) = held.absorb(more) {
                    self.held = Some(more);
                }
            }
            None => self.held = Some(more),
        }
    }
}

pub(crate) fn account_against(ledger: &Arc<Ledger>) {
    super::with_cache(|c| {
        c.account = Account {
            ledger: Some(Arc::clone(ledger)),
            held: None,
        };
        c.evict_until_fits(0);
    });
}

pub(crate) fn free() -> usize {
    super::with_cache(|c| {
        let own = c.budget.saturating_sub(c.used);
        let Some(ledger) = &c.account.ledger else {
            return own;
        };
        let held = c.account.held.as_ref().map_or(0, Reservation::bytes);
        let room = held
            .saturating_add(ledger.spare(Tier::Ram))
            .saturating_sub(c.used as u64);
        own.min(usize::try_from(room).unwrap_or(usize::MAX))
    })
}

pub(crate) fn shed(bytes: u64) -> u64 {
    super::with_cache(|c| {
        let before = c.used;
        let budget = c.budget;
        c.budget = before.saturating_sub(usize::try_from(bytes).unwrap_or(usize::MAX));
        c.evict_until_fits(0);
        c.budget = budget;
        (before - c.used) as u64
    })
}
