use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::{Condvar, Mutex, PoisonError};

pub struct Exclusive<T> {
    value: Mutex<Option<T>>,
    ready: Condvar,
}

impl<T> Exclusive<T> {
    pub fn new(value: T) -> Self {
        Self {
            value: Mutex::new(Some(value)),
            ready: Condvar::new(),
        }
    }

    pub fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        let mut value = {
            let mut slot = self.value.lock().unwrap_or_else(PoisonError::into_inner);
            loop {
                if let Some(value) = slot.take() {
                    break value;
                }
                slot = self
                    .ready
                    .wait(slot)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        };
        let result = catch_unwind(AssertUnwindSafe(|| f(&mut value)));
        *self.value.lock().unwrap_or_else(PoisonError::into_inner) = Some(value);
        self.ready.notify_one();
        match result {
            Ok(value) => value,
            Err(error) => resume_unwind(error),
        }
    }
}
