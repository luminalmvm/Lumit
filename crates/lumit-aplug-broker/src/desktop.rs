#[cfg(not(target_os = "macos"))]
use lumit_aplug::linux_editor as native;
#[cfg(target_os = "macos")]
use lumit_aplug::mac_editor as native;

pub(super) struct Event(std::thread::Thread);

impl Event {
    pub(super) fn new() -> Result<Self, String> {
        Ok(Self(std::thread::current()))
    }

    #[cfg(target_os = "macos")]
    pub(super) fn answers(&self) -> bool {
        main_queue::answers()
    }

    #[cfg(not(target_os = "macos"))]
    pub(super) fn answers(&self) -> bool {
        false
    }

    pub(super) fn signal(&self) -> Result<(), String> {
        self.0.unpark();
        Ok(())
    }

    pub(super) fn wait(&self, open: bool) -> Result<(), String> {
        if open || native::has_sources() {
            std::thread::park_timeout(std::time::Duration::from_millis(8));
        } else if cfg!(target_os = "macos") {
            // Nothing wakes a parked thread for a plugin's own timers.
            std::thread::park_timeout(std::time::Duration::from_millis(100));
        } else {
            std::thread::park();
        }
        Ok(())
    }

    pub(super) fn dispatch(&self, interrupt: impl Fn() -> bool) {
        native::dispatch_until(interrupt);
        crate::events::deliver();
    }
}

#[cfg(target_os = "macos")]
mod main_queue {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    static ASKED: AtomicUsize = AtomicUsize::new(0);
    static ANSWERED: AtomicUsize = AtomicUsize::new(0);

    extern "C" {
        static _dispatch_main_q: u8;
        fn dispatch_async_f(
            queue: *const u8,
            context: *mut c_void,
            work: extern "C" fn(*mut c_void),
        );
    }

    extern "C" fn answer(asked: *mut c_void) {
        ANSWERED.store(asked as usize, Ordering::Release);
    }

    pub(super) fn answers() -> bool {
        let asked = ASKED.fetch_add(1, Ordering::Relaxed) + 1;
        unsafe {
            dispatch_async_f(
                std::ptr::addr_of!(_dispatch_main_q),
                asked as *mut c_void,
                answer,
            );
        }
        let until = Instant::now() + Duration::from_millis(100);
        while ANSWERED.load(Ordering::Acquire) != asked {
            if Instant::now() >= until {
                return false;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        true
    }
}
