#[cfg(windows)]
#[allow(unsafe_code)]
pub(crate) fn raise(top: bool) {
    use windows::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST, THREAD_PRIORITY_TIME_CRITICAL,
    };
    let level = if top {
        THREAD_PRIORITY_TIME_CRITICAL
    } else {
        THREAD_PRIORITY_HIGHEST
    };
    // SAFETY: the pseudo handle of the calling thread needs no closing and is
    // valid for the call.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), level) };
}

#[cfg(not(windows))]
pub(crate) fn raise(_top: bool) {}
