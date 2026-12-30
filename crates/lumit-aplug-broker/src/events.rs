use std::time::{Duration, Instant};

const TURN: Duration = Duration::from_millis(5);

#[cfg(windows)]
mod system {
    use std::ffi::c_void;

    type Message = [u64; 6];

    #[link(name = "user32")]
    extern "system" {
        fn PeekMessageW(
            message: *mut Message,
            window: *mut c_void,
            first: u32,
            last: u32,
            remove: u32,
        ) -> i32;
        fn DispatchMessageW(message: *const Message) -> isize;
    }

    #[link(name = "ole32")]
    extern "system" {
        fn OleInitialize(reserved: *mut c_void) -> i32;
    }

    const REMOVE: u32 = 1;

    pub fn start() {
        // SAFETY: called once, on the thread every plugin call is made from.
        unsafe { OleInitialize(std::ptr::null_mut()) };
    }

    pub fn next() -> bool {
        let mut message: Message = [0; 6];
        // SAFETY: a writable buffer the size and alignment of Windows' MSG.
        unsafe {
            if PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, REMOVE) == 0 {
                return false;
            }
            DispatchMessageW(&message);
        }
        true
    }
}

#[cfg(target_os = "macos")]
mod system {
    use std::ffi::c_void;

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        static kCFRunLoopDefaultMode: *const c_void;
        fn CFRunLoopRunInMode(mode: *const c_void, seconds: f64, after_one: u8) -> i32;
    }

    const HANDLED_SOURCE: i32 = 4;

    pub fn start() {}

    pub fn next() -> bool {
        // SAFETY: the run loop's own mode name, on the main thread.
        unsafe { CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.0, 1) == HANDLED_SOURCE }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod system {
    pub fn start() {}

    pub fn next() -> bool {
        false
    }
}

pub use system::start;

pub fn deliver() {
    let began = Instant::now();
    while system::next() && began.elapsed() < TURN {}
}

#[cfg(all(test, windows))]
mod tests {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, Ordering};

    static CALLED: AtomicBool = AtomicBool::new(false);

    type Called = unsafe extern "system" fn(*mut c_void, u32, usize, u32);

    #[link(name = "user32")]
    extern "system" {
        fn SetTimer(window: *mut c_void, id: usize, every: u32, call: Option<Called>) -> usize;
    }

    unsafe extern "system" fn called(_: *mut c_void, _: u32, _: usize, _: u32) {
        CALLED.store(true, Ordering::Relaxed);
    }

    #[test]
    fn a_plugin_that_waits_on_the_message_queue_is_called() {
        // SAFETY: a timer on this thread, whose callback touches one atomic.
        assert_ne!(
            unsafe { SetTimer(std::ptr::null_mut(), 0, 10, Some(called)) },
            0
        );
        let began = std::time::Instant::now();
        while !CALLED.load(Ordering::Relaxed) && began.elapsed().as_secs() < 5 {
            std::thread::sleep(std::time::Duration::from_millis(20));
            super::deliver();
        }
        assert!(CALLED.load(Ordering::Relaxed));
    }
}
