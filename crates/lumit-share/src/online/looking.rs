use crate::{Person, Presence};
use parking_lot::Mutex;

/// What this end is looking at, and whether the others are still to be told.
/// The server keeps nobody's, so it is said again to whoever arrives.
#[derive(Default)]
pub(super) struct Looking(Mutex<(Presence, bool)>);

impl Looking {
    pub(super) fn at(&self, presence: Presence) {
        *self.0.lock() = (presence, true);
    }

    pub(super) fn untold(&self) -> Option<Presence> {
        let mut held = self.0.lock();
        std::mem::take(&mut held.1).then(|| held.0.clone())
    }

    pub(super) fn seated(&self, before: &[Person], now: &[Person]) {
        let new = |person: &Person| before.iter().all(|was| was.id != person.id);
        let mut held = self.0.lock();
        held.1 |= now.iter().any(new) && held.0 != Presence::default();
    }
}
