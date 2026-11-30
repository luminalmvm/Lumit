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

#[cfg(windows)]
pub(crate) struct ProAudio(usize);

#[cfg(windows)]
#[allow(unsafe_code)]
pub(crate) fn pro_audio() -> Option<ProAudio> {
    use windows::Win32::System::Threading::AvSetMmThreadCharacteristicsW;
    let mut task = 0u32;
    // SAFETY: a static task name and a local index. The handle is kept and
    // reverted when it is dropped.
    let handle =
        unsafe { AvSetMmThreadCharacteristicsW(windows::core::w!("Pro Audio"), &mut task) };
    handle.ok().map(|handle| ProAudio(handle.0.addr()))
}

#[cfg(windows)]
#[allow(unsafe_code)]
impl Drop for ProAudio {
    fn drop(&mut self) {
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::Threading::AvRevertMmThreadCharacteristics;
        // SAFETY: the handle came from `pro_audio` and is reverted once, here.
        let _ = unsafe {
            AvRevertMmThreadCharacteristics(HANDLE(std::ptr::without_provenance_mut(self.0)))
        };
    }
}

#[cfg(not(windows))]
pub(crate) struct ProAudio;

#[cfg(not(windows))]
pub(crate) fn pro_audio() -> Option<ProAudio> {
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_thread_is_raised_registered_and_let_go() {
        let done = std::thread::spawn(|| {
            super::raise(false);
            super::hurry(true);
            super::hurry(false);
            let _ = super::pro_audio();
        })
        .join();
        assert!(done.is_ok());
    }
}
