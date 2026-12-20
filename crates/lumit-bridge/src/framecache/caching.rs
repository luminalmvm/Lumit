use std::sync::atomic::{AtomicBool, Ordering};

static ON: AtomicBool = AtomicBool::new(true);

pub(crate) fn on() -> bool {
    ON.load(Ordering::Acquire)
}

pub(crate) fn set(on: bool) {
    if ON.swap(on, Ordering::AcqRel) != on {
        super::bar::invalidate();
        if !on {
            super::vram::request_clear();
        }
    }
}
