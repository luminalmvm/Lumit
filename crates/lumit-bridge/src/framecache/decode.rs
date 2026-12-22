use std::sync::atomic::{AtomicU64, Ordering};

static USED: AtomicU64 = AtomicU64::new(0);
static DECODERS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn publish(used: u64, decoders: u64) {
    USED.store(used, Ordering::Relaxed);
    DECODERS.store(decoders, Ordering::Relaxed);
}

/// `(used_bytes, open_decoders)`.
pub(crate) fn stats() -> (u64, u64) {
    (
        USED.load(Ordering::Relaxed),
        DECODERS.load(Ordering::Relaxed),
    )
}
