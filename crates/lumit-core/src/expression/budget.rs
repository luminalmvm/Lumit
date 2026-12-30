use std::cell::Cell;

const MAX_STEPS: u32 = 2_000_000;
const STACK_ROOM: usize = if cfg!(any(target_os = "ios", target_arch = "wasm32")) {
    600_000
} else {
    1_400_000
};

pub(super) const TOO_DEEP: &str =
    "expressions nest more than a hundred deep — most likely two properties refer to each other";

thread_local! {

    static EXTERNAL: Cell<bool> = const { Cell::new(false) };
    static RUNNING: Cell<u32> = const { Cell::new(0) };
    static BEGAN: Cell<usize> = const { Cell::new(0) };
    static ROOM: Cell<usize> = const { Cell::new(STACK_ROOM) };
    pub(super) static SPENT: Cell<u32> = const { Cell::new(0) };
    pub(super) static LIMIT: Cell<u32> = const { Cell::new(MAX_STEPS) };
}

pub(super) struct Running;

impl Running {
    pub(super) fn begin() -> Running {
        RUNNING.with(|running| {
            if running.get() == 0 {
                BEGAN.set(here());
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

fn here() -> usize {
    let mark = 0u8;
    std::ptr::from_ref(&mark).addr()
}

pub(super) fn give_room(bytes: usize) {
    ROOM.set(bytes);
}

pub(super) fn too_deep() -> bool {
    BEGAN.get().abs_diff(here()) > ROOM.get()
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
