use crate::linux_editor::events::Source;
use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};
use vst3::Steinberg::Linux::{
    IEventHandler, IEventHandlerTrait, IRunLoopTrait, ITimerHandler, ITimerHandlerTrait,
};
use vst3::Steinberg::{kInvalidArgument, kResultFalse, kResultOk};

type Key = (usize, Option<i32>);

#[derive(Default)]
pub(super) struct Sources(Mutex<BTreeMap<Key, Source>>);

impl Sources {
    fn insert(&self, key: Key, event: Option<Source>) -> i32 {
        let Some(event) = event else {
            return kResultFalse;
        };
        let mut sources = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if sources.len() >= 4096 || sources.contains_key(&key) {
            return kResultFalse;
        }
        sources.insert(key, event);
        kResultOk
    }

    fn remove(&self, id: usize, file: bool) -> i32 {
        let mut sources = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let keys: Vec<_> = sources
            .keys()
            .filter(|(p, fd)| *p == id && fd.is_some() == file)
            .copied()
            .collect();
        let removed: Vec<_> = keys
            .into_iter()
            .filter_map(|k| sources.remove(&k))
            .collect();
        drop(sources);
        if removed.is_empty() {
            kResultFalse
        } else {
            kResultOk
        }
    }

    pub(super) fn clear(&self) {
        let sources = std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner));
        drop(sources);
    }
}

macro_rules! run_loop {
    ($owner:ty) => {
        impl IRunLoopTrait for $owner {
            unsafe fn registerEventHandler(&self, handler: *mut IEventHandler, fd: i32) -> i32 {
                crate::callback(kInvalidArgument, || {
                    // SAFETY: The caller lends the event handler until registration returns.
                    let Some(event) = (unsafe { vst3::ComRef::from_raw(handler) }) else {
                        return kInvalidArgument;
                    };
                    let event = event.to_com_ptr();
                    self.sources.insert(
                        (handler as usize, Some(fd)),
                        Source::file(fd, 1, move |_| {
                            // SAFETY: The source owns a strong reference and dispatches on the main loop.
                            unsafe { event.onFDIsSet(fd) };
                        }),
                    )
                })
            }
            unsafe fn unregisterEventHandler(&self, handler: *mut IEventHandler) -> i32 {
                crate::callback(kInvalidArgument, || {
                    self.sources.remove(handler as usize, true)
                })
            }
            unsafe fn registerTimer(&self, handler: *mut ITimerHandler, ms: u64) -> i32 {
                crate::callback(kInvalidArgument, || {
                    // SAFETY: The caller lends the timer handler until registration returns.
                    let Some(timer) = (unsafe { vst3::ComRef::from_raw(handler) }) else {
                        return kInvalidArgument;
                    };
                    let Ok(ms) = u32::try_from(ms) else {
                        return kInvalidArgument;
                    };
                    let timer = timer.to_com_ptr();
                    self.sources.insert(
                        (handler as usize, None),
                        Source::timer(ms, move || {
                            // SAFETY: The main loop keeps the retained handler alive through this dispatch.
                            unsafe { timer.onTimer() };
                        }),
                    )
                })
            }
            unsafe fn unregisterTimer(&self, handler: *mut ITimerHandler) -> i32 {
                crate::callback(kInvalidArgument, || {
                    self.sources.remove(handler as usize, false)
                })
            }
        }
    };
}

run_loop!(super::HostContext);
run_loop!(super::editor::Frame);
