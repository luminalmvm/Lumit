use lumit_ml::{
    error::MlError,
    speech::Speech,
    store::{self, Installed},
};
use std::sync::atomic::{AtomicBool, Ordering};

static IN_USE: AtomicBool = AtomicBool::new(false);

#[derive(Default)]
pub(super) struct Session {
    active: Option<Speech>,
    generation: u64,
    owns_slot: bool,
}

impl Session {
    pub(super) fn model(
        &mut self,
        pack: &Installed,
        alignment: Option<&Installed>,
    ) -> Result<&mut Speech, MlError> {
        if !self.owns_slot {
            IN_USE
                .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
                .map_err(|_| MlError::Busy)?;
            self.owns_slot = true;
        }
        let generation = store::generation();
        let identity = lumit_ml::speech::identity_for(pack, alignment);
        if self.generation != generation
            || self
                .active
                .as_ref()
                .is_none_or(|m| m.identity() != identity)
        {
            self.active = None;
            self.active = Some(Speech::with_alignment(pack, alignment)?);
            self.generation = generation;
        }
        self.active.as_mut().ok_or(MlError::PackUnreadable)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if self.owns_slot {
            self.active = None;
            IN_USE.store(false, Ordering::Release);
        }
    }
}
