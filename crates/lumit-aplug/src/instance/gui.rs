use clap_sys::ext::gui::clap_host_gui;
use clap_sys::host::clap_host;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

#[derive(Debug, Default)]
pub(super) struct Requests {
    pub active: AtomicBool,
    pub closed: AtomicBool,
    pub destroyed: AtomicBool,
    pub show: AtomicBool,
    pub size: AtomicU64,
}

impl Requests {
    pub fn reset(&self) {
        self.active.store(false, Ordering::Release);
        self.closed.store(false, Ordering::Release);
        self.destroyed.store(false, Ordering::Release);
        self.show.store(false, Ordering::Release);
        self.size.store(0, Ordering::Release);
    }
}

pub(super) static GUI: clap_host_gui = clap_host_gui {
    resize_hints_changed: Some(hints),
    request_resize: Some(resize),
    request_show: Some(show),
    request_hide: Some(hide),
    closed: Some(closed),
};

fn request(host: *const clap_host, send: impl FnOnce(&Requests) -> bool) -> bool {
    crate::callback(false, || {
        // SAFETY: only the CLAP callbacks below supply the host, whose box outlives each callback.
        unsafe { super::flags(host) }.is_some_and(|flags| send(&flags.gui))
    })
}

unsafe extern "C" fn hints(host: *const clap_host) {
    request(host, |gui| {
        gui.size.store(u64::MAX, Ordering::Release);
        true
    });
}

unsafe extern "C" fn resize(host: *const clap_host, width: u32, height: u32) -> bool {
    if !(1..=32768).contains(&width) || !(1..=32768).contains(&height) {
        return false;
    }
    request(host, |gui| {
        gui.size.store(
            (u64::from(width) << 32) | u64::from(height),
            Ordering::Release,
        );
        true
    })
}

unsafe extern "C" fn show(host: *const clap_host) -> bool {
    request(host, |gui| {
        if !gui.active.load(Ordering::Acquire) || gui.closed.load(Ordering::Acquire) {
            return false;
        }
        gui.show.store(true, Ordering::Release);
        true
    })
}

unsafe extern "C" fn hide(host: *const clap_host) -> bool {
    request(host, |gui| {
        if !gui.active.load(Ordering::Acquire) {
            return false;
        }
        gui.closed.store(true, Ordering::Release);
        true
    })
}

unsafe extern "C" fn closed(host: *const clap_host, destroyed: bool) {
    request(host, |gui| {
        if destroyed {
            gui.destroyed.store(true, Ordering::Release);
        }
        gui.closed.store(true, Ordering::Release);
        true
    });
}
