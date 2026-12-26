use super::HostBox;
use crate::linux_editor::events::Source;
use clap_sys::ext::posix_fd_support::*;
use clap_sys::ext::timer_support::*;
use clap_sys::host::clap_host;
use clap_sys::plugin::clap_plugin;
use std::collections::BTreeMap;
use std::ffi::{c_void, CStr};
use std::sync::atomic::{AtomicPtr, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

#[derive(Default)]
pub(super) struct Sources {
    plugin: Arc<AtomicPtr<clap_plugin>>,
    next: AtomicU32,
    timers: Mutex<BTreeMap<u32, Source>>,
    files: Mutex<BTreeMap<i32, Source>>,
}

impl Sources {
    pub fn bind(&self, plugin: *const clap_plugin) {
        self.plugin.store(plugin.cast_mut(), Ordering::Release);
    }

    pub fn close(&self) {
        self.bind(std::ptr::null());
        let timers =
            std::mem::take(&mut *self.timers.lock().unwrap_or_else(PoisonError::into_inner));
        drop(timers);
        let files = std::mem::take(&mut *self.files.lock().unwrap_or_else(PoisonError::into_inner));
        drop(files);
    }

    fn listen(&self, fd: i32, flags: u32, modify: bool) -> bool {
        let interest = if flags & CLAP_POSIX_FD_READ != 0 {
            1
        } else {
            0
        } | if flags & CLAP_POSIX_FD_WRITE != 0 {
            4
        } else {
            0
        } | 8
            | 16
            | 32;
        let plugin = self.plugin.clone();
        let Some(source) = Source::file(fd, interest, move |ready| {
            let ptr = plugin.load(Ordering::Acquire);
            // SAFETY: the broker clears the instance pointer on this thread before destruction.
            let Some(get) = (unsafe { ptr.as_ref() }).and_then(|v| v.get_extension) else {
                return;
            };
            // SAFETY: the extension name selects the POSIX FD vtable for this live plug-in.
            let table = unsafe { get(ptr, CLAP_EXT_POSIX_FD_SUPPORT.as_ptr()) }
                .cast::<clap_plugin_posix_fd_support>();
            // SAFETY: extension tables may be null and otherwise live as long as this instance.
            if let Some(send) = (unsafe { table.as_ref() }).and_then(|v| v.on_fd) {
                let mut out = 0;
                if ready & 1 != 0 {
                    out |= CLAP_POSIX_FD_READ;
                }
                if ready & 4 != 0 {
                    out |= CLAP_POSIX_FD_WRITE;
                }
                if ready & (8 | 16 | 32) != 0 {
                    out |= CLAP_POSIX_FD_ERROR;
                }
                // SAFETY: the descriptor belongs to this registration and out contains only CLAP flags.
                unsafe { send(ptr, fd, out) };
            }
        }) else {
            return false;
        };
        let mut files = self.files.lock().unwrap_or_else(PoisonError::into_inner);
        if files.contains_key(&fd) != modify || (!modify && files.len() >= 4096) {
            return false;
        }
        let previous = files.insert(fd, source);
        drop(files);
        drop(previous);
        true
    }
}

fn with_sources(host: *const clap_host, run: impl FnOnce(&Sources) -> bool) -> bool {
    crate::callback(false, || {
        // SAFETY: the registered CLAP callbacks receive the host box for this instance.
        let owner = unsafe {
            host.as_ref()
                .and_then(|host| host.host_data.cast::<HostBox>().as_ref())
        };
        owner.is_some_and(|owner| run(&owner.sources))
    })
}

unsafe extern "C" fn add_timer(host: *const clap_host, ms: u32, id: *mut u32) -> bool {
    with_sources(host, |sources| {
        // SAFETY: CLAP supplies a writable timer identifier for the duration of this call.
        let Some(out) = (unsafe { id.as_mut() }) else {
            return false;
        };
        let plugin = sources.plugin.clone();
        let next = sources.next.fetch_add(1, Ordering::Relaxed);
        if next == u32::MAX {
            return false;
        }
        let Some(timer) = Source::timer(ms, move || {
            let ptr = plugin.load(Ordering::Acquire);
            // SAFETY: the broker clears the instance pointer on this thread before destruction.
            let Some(get) = (unsafe { ptr.as_ref() }).and_then(|v| v.get_extension) else {
                return;
            };
            // SAFETY: the extension name selects the timer vtable for this live plug-in.
            let table = unsafe { get(ptr, CLAP_EXT_TIMER_SUPPORT.as_ptr()) }
                .cast::<clap_plugin_timer_support>();
            // SAFETY: extension tables may be null and otherwise live as long as this instance.
            if let Some(send) = (unsafe { table.as_ref() }).and_then(|v| v.on_timer) {
                // SAFETY: the timer identifier belongs to this live registration.
                unsafe { send(ptr, next) };
            }
        }) else {
            return false;
        };
        let mut timers = sources
            .timers
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if timers.len() >= 4096 || timers.contains_key(&next) {
            return false;
        }
        timers.insert(next, timer);
        *out = next;
        true
    })
}

unsafe extern "C" fn remove_timer(host: *const clap_host, id: u32) -> bool {
    with_sources(host, |sources| {
        let timer = sources
            .timers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&id);
        timer.is_some()
    })
}

unsafe extern "C" fn add_file(host: *const clap_host, fd: i32, flags: u32) -> bool {
    with_sources(host, |s| s.listen(fd, flags, false))
}

unsafe extern "C" fn modify_file(host: *const clap_host, fd: i32, flags: u32) -> bool {
    with_sources(host, |s| s.listen(fd, flags, true))
}

unsafe extern "C" fn remove_file(host: *const clap_host, fd: i32) -> bool {
    with_sources(host, |sources| {
        let source = sources
            .files
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&fd);
        source.is_some()
    })
}

pub(super) fn host_extension(id: &CStr) -> *const c_void {
    static FILES: clap_host_posix_fd_support = clap_host_posix_fd_support {
        register_fd: Some(add_file),
        modify_fd: Some(modify_file),
        unregister_fd: Some(remove_file),
    };
    static TIMERS: clap_host_timer_support = clap_host_timer_support {
        register_timer: Some(add_timer),
        unregister_timer: Some(remove_timer),
    };
    if id == CLAP_EXT_TIMER_SUPPORT {
        return std::ptr::from_ref(&TIMERS).cast();
    }
    if id == CLAP_EXT_POSIX_FD_SUPPORT {
        return std::ptr::from_ref(&FILES).cast();
    }
    std::ptr::null()
}
