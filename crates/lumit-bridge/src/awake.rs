//! Keeping the computer awake while an export runs or a remote export's files
//! move.
//!
//! A computer that sleeps halfway through an export stops it, and one that
//! sleeps while a job's files cross keeps the other computer waiting. So while
//! anything holds it, the system is asked not to sleep, and let go when the
//! last hold goes. The screen may still turn off.
//!
//! Threads: whichever asks. Holds are counted under one lock, and the only
//! call made inside it is the system's own, which answers at once.

use std::sync::Mutex;

/// Why the computer is kept awake, for whoever asks the system.
const WHY: &str = "Lumit is exporting";

pub(crate) struct Awake(());

static HOLDS: Mutex<(usize, Option<Keeper>)> = Mutex::new((0, None));

/// Keep the computer awake until the answer is dropped. Overlapping holds are
/// one.
pub(crate) fn hold() -> Awake {
    if let Ok(mut holds) = HOLDS.lock() {
        holds.0 += 1;
        if holds.1.is_none() {
            holds.1 = Keeper::begin();
        }
    }
    Awake(())
}

impl Drop for Awake {
    fn drop(&mut self) {
        let Ok(mut holds) = HOLDS.lock() else {
            return;
        };
        holds.0 = holds.0.saturating_sub(1);
        if holds.0 == 0 {
            if let Some(keeper) = holds.1.take() {
                keeper.end();
            }
        }
    }
}

#[cfg(windows)]
struct Keeper(isize);

#[cfg(windows)]
impl Keeper {
    fn begin() -> Option<Keeper> {
        use windows::Win32::System::Power::{
            PowerCreateRequest, PowerRequestSystemRequired, PowerSetRequest,
        };
        use windows::Win32::System::Threading::{
            POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0,
        };
        let mut why: Vec<u16> = WHY.encode_utf16().chain([0]).collect();
        let context = REASON_CONTEXT {
            Version: 0,
            Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
            Reason: REASON_CONTEXT_0 {
                SimpleReasonString: windows::core::PWSTR(why.as_mut_ptr()),
            },
        };
        // SAFETY: `context` and the string it points at outlive the call,
        // which copies the string. The handle is checked before it is used,
        // and closed again if the request is refused.
        unsafe {
            let request = PowerCreateRequest(&context).ok()?;
            if PowerSetRequest(request, PowerRequestSystemRequired).is_err() {
                let _ = windows::Win32::Foundation::CloseHandle(request);
                return None;
            }
            Some(Keeper(request.0 as isize))
        }
    }

    fn end(self) {
        use windows::Win32::Foundation::{CloseHandle, HANDLE};
        use windows::Win32::System::Power::{PowerClearRequest, PowerRequestSystemRequired};
        let request = HANDLE(self.0 as *mut std::ffi::c_void);
        // SAFETY: the handle is the one `begin` made and nothing else has
        // closed it. It is cleared and closed once, here.
        unsafe {
            let _ = PowerClearRequest(request, PowerRequestSystemRequired);
            let _ = CloseHandle(request);
        }
    }
}

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux::Keeper;

#[cfg(target_os = "macos")]
struct Keeper(
    objc2::rc::Retained<objc2::runtime::ProtocolObject<dyn objc2_foundation::NSObjectProtocol>>,
);

// SAFETY: the activity is only ever handed back to `endActivity:`, which takes
// it on any thread.
#[cfg(target_os = "macos")]
unsafe impl Send for Keeper {}

#[cfg(target_os = "macos")]
impl Keeper {
    fn begin() -> Option<Keeper> {
        use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};
        Some(Keeper(
            NSProcessInfo::processInfo().beginActivityWithOptions_reason(
                NSActivityOptions::UserInitiated,
                &NSString::from_str(WHY),
            ),
        ))
    }

    fn end(self) {
        // SAFETY: the activity is the one `begin` was given, ended once.
        unsafe { objc2_foundation::NSProcessInfo::processInfo().endActivity(&self.0) }
    }
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
struct Keeper;

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
impl Keeper {
    fn begin() -> Option<Keeper> {
        let _ = WHY;
        None
    }

    fn end(self) {}
}

#[cfg(all(test, target_os = "macos"))]
#[allow(clippy::unwrap_used)]
mod tests {
    #[test]
    fn an_export_holds_lumit_itself_awake() {
        let _held = super::hold();
        let out = std::process::Command::new("pmset")
            .args(["-g", "assertions"])
            .output()
            .unwrap();
        let ours = format!("pid {}(", std::process::id());
        assert!(String::from_utf8_lossy(&out.stdout)
            .lines()
            .any(|l| l.contains(&ours) && l.contains(super::WHY)));
    }
}
