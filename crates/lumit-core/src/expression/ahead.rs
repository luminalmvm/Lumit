use std::cell::Cell;
use std::sync::Arc;

use super::ExpressionContext;

thread_local! {
    static BY: Cell<f64> = const { Cell::new(0.0) };
}

pub(super) struct Restore(f64);

impl Drop for Restore {
    fn drop(&mut self) {
        BY.set(self.0);
    }
}

pub(crate) fn ahead<T>(by: f64, work: impl FnOnce() -> T) -> T {
    let _restore = Restore(BY.replace(by));
    work()
}

pub(super) fn taken(
    context: Option<Arc<ExpressionContext>>,
    t: f64,
) -> (Option<Arc<ExpressionContext>>, f64, Restore) {
    let by = BY.replace(0.0);
    let restore = Restore(by);
    if by == 0.0 {
        return (context, t, restore);
    }
    let mut moved = context.map_or_else(ExpressionContext::detached, |c| (*c).clone());
    moved.comp_time += by;
    (Some(Arc::new(moved)), t + by, restore)
}
