use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
pub struct Stamp(Option<u64>);

impl Stamp {
    pub fn now() -> Self {
        Self(ticks())
    }

    pub fn elapsed_ns(self) -> Option<u64> {
        ticks()?.checked_sub(self.0?)
    }
}

#[cfg(windows)]
fn ticks() -> Option<u64> {
    use std::sync::OnceLock;
    use windows_sys::Win32::System::Performance::{
        QueryPerformanceCounter, QueryPerformanceFrequency,
    };
    static HZ: OnceLock<i64> = OnceLock::new();
    let hz = *HZ.get_or_init(|| {
        let mut frequency = 0;
        // SAFETY: the OS writes one signed 64 bit value into this local.
        unsafe { QueryPerformanceFrequency(&mut frequency) };
        frequency
    });
    let mut counter = 0;
    // SAFETY: counter is valid writable memory for the duration of the call.
    if hz <= 0 || unsafe { QueryPerformanceCounter(&mut counter) } == 0 {
        return None;
    }
    u64::try_from(i128::from(counter) * 1_000_000_000 / i128::from(hz)).ok()
}

#[cfg(unix)]
fn ticks() -> Option<u64> {
    let mut time = std::mem::MaybeUninit::<libc::timespec>::uninit();
    // SAFETY: clock_gettime initializes a complete timespec on success.
    let time = unsafe {
        if libc::clock_gettime(libc::CLOCK_MONOTONIC, time.as_mut_ptr()) != 0 {
            return None;
        }
        time.assume_init()
    };
    u64::try_from(i128::from(time.tv_sec) * 1_000_000_000 + i128::from(time.tv_nsec)).ok()
}
