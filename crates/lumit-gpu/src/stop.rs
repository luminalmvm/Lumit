use std::cell::Cell;

thread_local! {
    static STOP: Cell<Option<fn() -> bool>> = const { Cell::new(None) };
    static SHORT: Cell<bool> = const { Cell::new(false) };
}

pub fn stop_when(check: Option<fn() -> bool>) -> Option<fn() -> bool> {
    STOP.with(|stop| stop.replace(check))
}

pub(crate) fn stopping() -> bool {
    STOP.with(Cell::get).is_some_and(|asked| asked())
}

pub fn cut_short(short: bool) -> bool {
    SHORT.with(|s| s.replace(short))
}

#[must_use]
pub fn is_short() -> bool {
    SHORT.with(Cell::get)
}
