#[cfg(windows)]
#[allow(unsafe_code)]
pub(crate) fn raise(top: bool) {
    use windows::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL, THREAD_PRIORITY_HIGHEST,
    };
    let level = if top {
        THREAD_PRIORITY_HIGHEST
    } else {
        THREAD_PRIORITY_ABOVE_NORMAL
    };
    // SAFETY: the pseudo handle of the calling thread needs no closing and is
    // valid for the call.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), level) };
}

#[cfg(not(windows))]
pub(crate) fn raise(_top: bool) {}

#[cfg(windows)]
#[allow(unsafe_code)]
pub(crate) fn hurry(on: bool) {
    use windows::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL, THREAD_PRIORITY_NORMAL,
    };
    let level = if on {
        THREAD_PRIORITY_ABOVE_NORMAL
    } else {
        THREAD_PRIORITY_NORMAL
    };
    // SAFETY: as in `raise`.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), level) };
}

#[cfg(not(windows))]
pub(crate) fn hurry(_on: bool) {}
