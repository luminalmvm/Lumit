use crate::fx::effects::{bake_points, track_points};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::thread::LocalKey;
use uuid::Uuid;

pub struct View<T>(pub &'static LocalKey<RefCell<Option<Arc<T>>>>)
where
    T: 'static;

impl<T> View<T> {
    pub fn read<R>(&self, frozen: impl FnOnce(&T) -> R, live: impl FnOnce() -> R) -> R {
        self.0
            .with_borrow(|current| current.as_deref().map_or_else(live, frozen))
    }

    pub fn with<R>(&self, value: Arc<T>, read: impl FnOnce() -> R) -> R {
        struct Restore<'a, T>(&'a View<T>, Option<Arc<T>>);
        impl<T> Drop for Restore<'_, T> {
            fn drop(&mut self) {
                self.0 .0.set(self.1.take());
            }
        }
        let _restore = Restore(self, self.0.replace(Some(value)));
        read()
    }
}

#[derive(Default)]
pub struct Points {
    pub(crate) tracked: HashMap<Uuid, Arc<track_points::Baked>>,
    pub(crate) baked: HashMap<Uuid, Arc<bake_points::Baked>>,
}

thread_local! {
    static CAPTURED: RefCell<Option<Arc<Points>>> = const { RefCell::new(None) };
}

pub(crate) static POINTS: View<Points> = View(&CAPTURED);

impl Points {
    pub fn capture(&mut self, id: Uuid) {
        if let Some(answer) = track_points::baked(id) {
            self.tracked.insert(id, answer);
        }
        if let Some(answer) = bake_points::baked(id) {
            self.baked.insert(id, answer);
        }
    }

    pub fn with<R>(self: &Arc<Self>, read: impl FnOnce() -> R) -> R {
        POINTS.with(self.clone(), read)
    }
}
