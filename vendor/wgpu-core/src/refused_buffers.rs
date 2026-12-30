use std::{
    collections::HashMap,
    ptr::NonNull,
    sync::{Mutex, MutexGuard, PoisonError},
};

use crate::id::BufferId;

/// Memory for the buffers that were asked for already mapped and could not be made. WebGPU says
/// writing to one works as usual, and only using it afterwards is an error.
#[derive(Debug, Default)]
pub(crate) struct RefusedBuffers(Mutex<HashMap<BufferId, Vec<u64>>>);

impl RefusedBuffers {
    fn held(&self) -> MutexGuard<'_, HashMap<BufferId, Vec<u64>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn hold(&self, id: BufferId, bytes: u64) {
        let Ok(words) = usize::try_from(bytes.div_ceil(8).max(1)) else {
            return;
        };
        let mut memory = Vec::new();
        if memory.try_reserve_exact(words).is_ok() {
            memory.resize(words, 0);
            self.held().insert(id, memory);
        }
    }

    pub(crate) fn range(
        &self,
        id: BufferId,
        offset: u64,
        size: Option<u64>,
    ) -> Option<(NonNull<u8>, u64)> {
        let mut held = self.held();
        let memory = held.get_mut(&id)?;
        let whole = memory.len() as u64 * 8;
        let size = size.unwrap_or(whole.checked_sub(offset)?);
        if offset.checked_add(size)? > whole {
            return None;
        }
        let start = usize::try_from(offset).ok()?;
        let start = memory.as_mut_ptr().cast::<u8>().wrapping_add(start);
        Some((NonNull::new(start)?, size))
    }

    pub(crate) fn release(&self, id: BufferId) -> bool {
        self.held().remove(&id).is_some()
    }
}
