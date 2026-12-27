use std::cell::Cell;

const MAX_STEPS: u32 = 2_000_000;

thread_local! {

    static EXTERNAL: Cell<bool> = const { Cell::new(false) };
    static RUNNING: Cell<u32> = const { Cell::new(0) };
    pub(super) static SPENT: Cell<u32> = const { Cell::new(0) };
    pub(super) static LIMIT: Cell<u32> = const { Cell::new(MAX_STEPS) };
}

pub(super) struct Running;

impl Running {
    pub(super) fn begin() -> Running {
        RUNNING.with(|running| {
            if running.get() == 0 {
                SPENT.with(|spent| spent.set(0));
                EXTERNAL.with(|value| value.set(false));
            }
            running.set(running.get() + 1);
        });
        Running
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.with(|running| running.set(running.get().saturating_sub(1)));
    }
}

pub(super) fn sparingly<T>(steps: u32, work: impl FnOnce() -> T) -> T {
    let before = LIMIT.with(|limit| limit.replace(steps.min(MAX_STEPS)));
    let running = Running::begin();
    let done = work();
    drop(running);
    LIMIT.with(|limit| limit.set(before));
    done
}

pub(super) fn charge(work: u32) -> bool {
    SPENT.with(|spent| spent.set(spent.get().saturating_add(work)));
    !spent_out()
}

pub(super) fn spent_out() -> bool {
    SPENT.with(Cell::get) > LIMIT.with(Cell::get)
}

pub(super) fn at_root() -> bool {
    RUNNING.with(Cell::get) == 0
}

pub(super) fn external() {
    EXTERNAL.with(|value| value.set(true));
}

pub(super) fn reusable() -> bool {
    !EXTERNAL.with(Cell::get) && !spent_out()
}
