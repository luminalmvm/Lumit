//! Epoch cancellation (docs/impl/playback-scheduler.md §1): the mechanism by
//! which stale work stops itself.
//!
//! In plain terms: every piece of scheduled work carries a ticket stamped
//! with the number that was on the wall when it started. Scrubbing, stopping,
//! or editing turns the wall number over; workers glance at the wall between
//! small steps ("is my ticket still current?") and quietly stop if it isn't.
//! Nothing is ever force-killed — force-killing is how state gets corrupted —
//! everything checks and steps aside. The engineering rule (14 §cancellation)
//! is that every loop over frames, rows, nodes, or dispatches checks its
//! token at least every ~10 ms of work.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cancelled;

impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("cancelled")
    }
}

impl std::error::Error for Cancelled {}

/// One interaction context's epoch counter (scrub, playback, device…).
/// Cloning shares the counter; `bump` invalidates every outstanding token.
#[derive(Clone, Default)]
pub struct Epoch(Arc<AtomicU64>);

impl Epoch {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn bump(&self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }

    pub fn token(&self) -> EpochToken {
        EpochToken {
            epoch: self.clone(),
            seen: self.0.load(Ordering::Relaxed),
        }
    }
}

pub struct EpochToken {
    epoch: Epoch,
    seen: u64,
}

impl EpochToken {
    #[inline]
    pub fn cancelled(&self) -> bool {
        self.epoch.0.load(Ordering::Relaxed) != self.seen
    }

    #[inline]
    pub fn check(&self) -> Result<(), Cancelled> {
        if self.cancelled() {
            Err(Cancelled)
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn bump_invalidates_outstanding_tokens_only() {
        let epoch = Epoch::new();
        let old = epoch.token();
        assert!(old.check().is_ok());
        epoch.bump();
        assert!(old.cancelled());
        assert_eq!(old.check(), Err(Cancelled));
        let fresh = epoch.token();
        assert!(fresh.check().is_ok());
    }
}
