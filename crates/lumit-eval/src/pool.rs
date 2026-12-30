/// Worker-thread count for a machine with `cores` logical cores:
/// `cores − 3, min 2` (docs/impl/playback-scheduler.md §2 — the three
/// reserved cores are the UI thread, the GPU-submit thread and the OS/audio
/// headroom).
#[must_use]
pub fn worker_threads(cores: usize) -> usize {
    cores.saturating_sub(3).max(2)
}
