use crate::fx::effects::{bake_points, track_points};
use std::cell::RefCell;
use std::collections::HashMap;
use std::marker::PhantomData;
use std::sync::Arc;
use std::thread::LocalKey;
use uuid::Uuid;

pub struct View<T: 'static>(pub &'static LocalKey<RefCell<Option<Arc<T>>>>);

pub struct Held<T: 'static> {
    key: &'static LocalKey<RefCell<Option<Arc<T>>>>,
    previous: Option<Arc<T>>,
    here: PhantomData<*const ()>,
}

impl<T: 'static> Drop for Held<T> {
    fn drop(&mut self) {
        self.key.set(self.previous.take());
    }
}

impl<T: 'static> View<T> {
    pub fn read<R>(&self, frozen: impl FnOnce(&T) -> R, live: impl FnOnce() -> R) -> R {
        self.0
            .with_borrow(|current| current.as_deref().map_or_else(live, frozen))
    }

    #[must_use]
    pub fn hold(&self, value: Arc<T>) -> Held<T> {
        Held {
            key: self.0,
            previous: self.0.replace(Some(value)),
            here: PhantomData,
        }
    }

    pub fn with<R>(&self, value: Arc<T>, read: impl FnOnce() -> R) -> R {
        let _held = self.hold(value);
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
