//! The claim this Lumit holds on the saved project it has open
//! (`lumit_project::OpenClaim`), and bringing forward the window of a Lumit
//! that holds one already.
//!
//! One claim for the process, because one project is open at a time. Called
//! from whichever thread is opening, saving or closing, and the lock here is
//! held for one assignment.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use lumit_core::model::Fingerprint;
use lumit_project::{OpenClaim, ProjectError};
use uuid::Uuid;

static HELD: Mutex<Option<(Uuid, OpenClaim)>> = Mutex::new(None);
static AS_LEFT: Mutex<Option<HashMap<PathBuf, Fingerprint>>> = Mutex::new(None);

fn as_left() -> MutexGuard<'static, Option<HashMap<PathBuf, Fingerprint>>> {
    AS_LEFT.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn remember(path: &Path) {
    let mut files = as_left();
    let files = files.get_or_insert_with(HashMap::new);
    match lumit_project::fingerprint_path(path) {
        Ok(now) => files.insert(path.to_path_buf(), now),
        Err(_) => files.remove(path),
    };
}

pub(crate) fn keep_other(path: &Path) -> Result<Option<PathBuf>, ProjectError> {
    let known = as_left()
        .as_ref()
        .and_then(|files| files.get(path).cloned());
    let Some(known) = known else {
        return Ok(None);
    };
    let kept = lumit_project::beside::keep_other(path, &known)?;
    if kept.is_some() {
        remember(path);
    }
    Ok(kept)
}

/// Claim the project saved at `path`, without letting go of the claim held.
///
/// `Ok(None)` when this process has it open already, or when no claim can be
/// made, and neither stops an open. `Err` is the process that has it instead.
pub(crate) fn take(path: &Path) -> Result<Option<OpenClaim>, u32> {
    match OpenClaim::take(path) {
        Err(holder) if holder == std::process::id() => Ok(None),
        taken => taken,
    }
}

/// `project` is now the open project, saved at `path` or with no file yet,
/// and `fresh` is the claim taken for it. The claim held before is let go,
/// unless it is on this same file.
pub(crate) fn settle(project: Uuid, path: Option<&Path>, fresh: Option<OpenClaim>) {
    if let Some(path) = path {
        lumit_project::beside::clear_torn(path);
    }
    let Ok(mut held) = HELD.lock() else {
        return;
    };
    let kept = held
        .take()
        .filter(|(_, claim)| path.is_some_and(|path| claim.covers(path)));
    *held = fresh
        .or(kept.map(|(_, claim)| claim))
        .map(|claim| (project, claim));
}

/// `project` has closed, so its claim goes. One closed after another has
/// replaced it holds none.
pub(crate) fn release(project: Uuid) {
    if let Ok(mut held) = HELD.lock() {
        if held.as_ref().is_some_and(|(owner, _)| *owner == project) {
            *held = None;
        }
    }
}

#[cfg(all(windows, feature = "desktop-vulkan"))]
pub(crate) fn reopen_after_card_loss() {
    use windows::core::w;
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowThreadProcessId, PostMessageW, RegisterWindowMessageW,
    };

    const LOST: WPARAM = WPARAM(1);

    unsafe extern "system" fn each(window: HWND, message: LPARAM) -> BOOL {
        let mut process = 0;
        // SAFETY: plain calls on a window the system has just named.
        unsafe {
            GetWindowThreadProcessId(window, Some(&mut process));
            if process == std::process::id() {
                let _ = PostMessageW(window, message.0 as u32, LOST, LPARAM(0));
            }
        }
        BOOL::from(true)
    }

    static ASKED: std::sync::Once = std::sync::Once::new();
    ASKED.call_once(|| {
        // SAFETY: `each` is given the message's number, not a pointer.
        unsafe {
            let message = RegisterWindowMessageW(w!("LumitGraphics"));
            let _ = EnumWindows(Some(each), LPARAM(message as isize));
        }
    });
}

/// Bring the main window of the process `holder` forward, restored if it was
/// minimised. False when it has no window to show or Windows will not move it.
///
/// Windows lets the program the person has just used hand the foreground on,
/// and whoever asked to open a project has just used this one.
#[cfg(windows)]
pub(crate) fn bring_forward(holder: u32) -> bool {
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindow, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
        SetForegroundWindow, ShowWindow, GW_OWNER, SW_RESTORE,
    };

    struct Search {
        process: u32,
        window: Option<HWND>,
    }

    unsafe extern "system" fn each(window: HWND, search: LPARAM) -> BOOL {
        // SAFETY: `search` is the `Search` given to `EnumWindows` below. It
        // outlives that call and nothing else reads it meanwhile.
        let search = unsafe { &mut *(search.0 as *mut Search) };
        let mut process = 0;
        // SAFETY: plain questions about a window the system has just named.
        // A main window is one that shows and that no other window owns.
        let main = unsafe {
            GetWindowThreadProcessId(window, Some(&mut process));
            process == search.process
                && IsWindowVisible(window).as_bool()
                && GetWindow(window, GW_OWNER).map_or(true, |owner| owner.is_invalid())
        };
        if main {
            search.window = Some(window);
        }
        // False ends the search.
        BOOL::from(!main)
    }

    let mut search = Search {
        process: holder,
        window: None,
    };
    // SAFETY: `each` is given a pointer to `search`, which lives until the
    // end of this function. The other calls take a window handle and nothing
    // else, and a window that has gone since it was found is refused.
    unsafe {
        // A search ended early reads as a failure, so the answer is the
        // window and not the result.
        let _ = EnumWindows(Some(each), LPARAM(&raw mut search as isize));
        let Some(window) = search.window else {
            return false;
        };
        if IsIconic(window).as_bool() {
            let _ = ShowWindow(window, SW_RESTORE);
        }
        SetForegroundWindow(window).as_bool()
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn bring_forward(holder: u32) -> bool {
    use std::ffi::{c_char, c_void};

    type Id = *mut c_void;
    type Find = unsafe extern "C" fn(Id, Id, i32) -> Id;
    type Text = unsafe extern "C" fn(Id, Id, *const c_char) -> Id;
    type Shared = unsafe extern "C" fn(Id, Id) -> Id;
    type Post = unsafe extern "C" fn(Id, Id, Id, Id, Id, i8);
    type Activate = unsafe extern "C" fn(Id, Id, usize) -> i8;

    // AppKit is named so that the class is there to be found in a program
    // that is not an application, a test above all.
    #[link(name = "AppKit", kind = "framework")]
    #[link(name = "objc")]
    extern "C" {
        fn objc_getClass(name: *const c_char) -> Id;
        fn sel_registerName(name: *const c_char) -> Id;
        fn objc_msgSend();
        fn objc_autoreleasePoolPush() -> *mut c_void;
        fn objc_autoreleasePoolPop(pool: *mut c_void);
    }
    const ALL_WINDOWS: usize = 1;

    let Ok(pid) = std::ffi::CString::new(holder.to_string()) else {
        return false;
    };
    let Ok(holder) = i32::try_from(holder) else {
        return false;
    };
    // SAFETY: the names are NUL-terminated strings. `objc_msgSend` is called
    // through the signature of the method each selector names, which is how
    // the runtime means it to be called: `pid_t`, `const char *`, `NSUInteger`
    // and `BOOL` as Rust's matching types, objects as pointers. A message to
    // nil does nothing and answers nil, and `app` is checked all the same.
    // The objects made are autoreleased, and the pool they go into is opened
    // and drained here, on this thread.
    unsafe {
        let pool = objc_autoreleasePoolPush();
        let send = objc_msgSend as unsafe extern "C" fn();
        let find = std::mem::transmute::<unsafe extern "C" fn(), Find>(send);
        let text = std::mem::transmute::<unsafe extern "C" fn(), Text>(send);
        let shared = std::mem::transmute::<unsafe extern "C" fn(), Shared>(send);
        let post = std::mem::transmute::<unsafe extern "C" fn(), Post>(send);
        let activate = std::mem::transmute::<unsafe extern "C" fn(), Activate>(send);
        let app = find(
            objc_getClass(c"NSRunningApplication".as_ptr()),
            sel_registerName(c"runningApplicationWithProcessIdentifier:".as_ptr()),
            holder,
        );
        if !app.is_null() {
            let string = objc_getClass(c"NSString".as_ptr());
            let utf8 = sel_registerName(c"stringWithUTF8String:".as_ptr());
            post(
                shared(
                    objc_getClass(c"NSDistributedNotificationCenter".as_ptr()),
                    sel_registerName(c"defaultCenter".as_ptr()),
                ),
                sel_registerName(
                    c"postNotificationName:object:userInfo:deliverImmediately:".as_ptr(),
                ),
                text(
                    string,
                    utf8,
                    c"io.github.luminalmvm.lumitFlutter.reveal".as_ptr(),
                ),
                text(string, utf8, pid.as_ptr()),
                std::ptr::null_mut(),
                1,
            );
        }
        let forward = !app.is_null()
            && activate(
                app,
                sel_registerName(c"activateWithOptions:".as_ptr()),
                ALL_WINDOWS,
            ) != 0;
        objc_autoreleasePoolPop(pool);
        forward
    }
}

/// Nothing here brings another program's window forward on Linux, where a
/// compositor decides that. The caller says the project is open in another
/// window instead.
#[cfg(not(any(windows, target_os = "macos")))]
pub(crate) fn bring_forward(_holder: u32) -> bool {
    false
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::bring_forward;

    /// The half a test can reach without taking the screen from whoever is
    /// running it: a process that is no application is not brought forward.
    /// This test program is one such, and has no window.
    #[test]
    fn a_process_that_is_no_application_is_not_brought_forward() {
        assert!(!bring_forward(std::process::id()));
        assert!(!bring_forward(u32::MAX));
    }
}
