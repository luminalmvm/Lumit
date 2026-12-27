use crate::instance::HostError;
use crate::ipc::proto::EditorPlacement;
use std::cell::Cell;
use std::ffi::{c_char, c_int, c_void, CString};

type Ptr = *mut c_void;

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {}
#[link(name = "AppKit", kind = "framework")]
extern "C" {}
#[link(name = "objc")]
extern "C" {
    fn lumit_editor_open(title: *const c_char) -> Ptr;
    fn lumit_editor_content(handle: Ptr) -> Ptr;
    fn lumit_editor_resize(handle: Ptr, width: c_int, height: c_int) -> c_int;
    fn lumit_editor_place(handle: Ptr, x: c_int, y: c_int);
    fn lumit_editor_origin(handle: Ptr, xy: *mut c_int);
    fn lumit_editor_front(handle: Ptr);
    fn lumit_editor_visible(handle: Ptr) -> c_int;
    fn lumit_editor_stack(handle: Ptr);
    fn lumit_editor_close(handle: Ptr);
    fn lumit_editor_dispatch() -> c_int;
}

pub struct EditorWindow {
    window: isize,
    sized: Cell<bool>,
}

impl EditorWindow {
    pub fn new(title: &str, _: EditorPlacement) -> Result<Self, HostError> {
        let title = CString::new(title).map_err(|_| HostError::EditorUnavailable)?;
        // SAFETY: AppKit receives a NUL-terminated title and transfers a retained window on success.
        let window = unsafe { lumit_editor_open(title.as_ptr()) };
        if window.is_null() {
            return Err(HostError::EditorUnavailable);
        }
        Ok(Self {
            window: window as isize,
            sized: Cell::new(false),
        })
    }

    pub fn handle(&self) -> Ptr {
        self.window as Ptr
    }

    pub(crate) fn content_handle(&self) -> Ptr {
        // SAFETY: The attached view is borrowed from the window for its lifetime.
        unsafe { lumit_editor_content(self.handle()) }
    }

    pub fn resize(&self, width: i32, height: i32) -> bool {
        resize(self.window, width, height)
    }

    pub(crate) fn sync_scale(&self, apply: impl FnOnce(f64)) {
        if !self.sized.replace(true) {
            apply(1.0);
        }
    }

    pub fn show(&self) {
        // SAFETY: The main thread owns the retained window.
        unsafe { lumit_editor_front(self.handle()) }
    }

    pub(crate) fn sync_stacking(&self) {
        // SAFETY: The window is still retained during this main-thread update.
        unsafe { lumit_editor_stack(self.handle()) }
    }

    pub fn visible(&self) -> bool {
        // SAFETY: The window remains live until Drop.
        unsafe { lumit_editor_visible(self.handle()) != 0 }
    }

    pub fn origin(&self) -> Option<[i32; 2]> {
        let mut xy = [0; 2];
        // SAFETY: The native call writes exactly two signed coordinates.
        unsafe { lumit_editor_origin(self.handle(), xy.as_mut_ptr()) }
        Some(xy)
    }

    pub fn place(&self, origin: Option<[i32; 2]>) {
        if let Some([x, y]) = origin {
            // SAFETY: The retained window is placed on its owning thread.
            unsafe { lumit_editor_place(self.handle(), x, y) }
        }
    }
}

pub(crate) fn resize(handle: isize, width: i32, height: i32) -> bool {
    // SAFETY: The native shim checks the token against live windows before use.
    unsafe { lumit_editor_resize(handle as Ptr, width, height) != 0 }
}

impl Drop for EditorWindow {
    fn drop(&mut self) {
        // SAFETY: Drop returns the retained window to AppKit exactly once.
        unsafe { lumit_editor_close(self.handle()) }
    }
}

pub fn dispatch_until(interrupt: impl Fn() -> bool) {
    for _ in 0..64 {
        // SAFETY: The broker drains AppKit events on its main thread.
        if interrupt() || unsafe { lumit_editor_dispatch() } == 0 {
            break;
        }
    }
}

pub fn has_sources() -> bool {
    false
}
