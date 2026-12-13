use crate::instance::HostError;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &[u16] = &[
    76, 117, 109, 105, 116, 65, 117, 100, 105, 111, 69, 100, 105, 116, 111, 114, 0,
];
const STYLE: u32 = WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN | WS_CLIPSIBLINGS;

pub struct EditorWindow(isize);

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_CLOSE {
        unsafe { ShowWindow(window, SW_HIDE) };
        0
    } else {
        unsafe { DefWindowProcW(window, message, wparam, lparam) }
    }
}

impl EditorWindow {
    pub fn new(title: &str) -> Result<Self, HostError> {
        static REGISTERED: OnceLock<bool> = OnceLock::new();
        let instance = unsafe { GetModuleHandleW(null()) };
        if !*REGISTERED.get_or_init(|| {
            let class = WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                lpszClassName: CLASS.as_ptr(),
                ..Default::default()
            };
            unsafe { RegisterClassW(&class) != 0 }
        }) {
            return Err(HostError::EditorUnavailable);
        }
        let title: Vec<u16> = title.encode_utf16().chain([0]).collect();
        let window = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                CLASS.as_ptr(),
                title.as_ptr(),
                STYLE,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                640,
                480,
                null_mut(),
                null_mut(),
                instance,
                null(),
            )
        };
        if window.is_null() {
            Err(HostError::EditorUnavailable)
        } else {
            Ok(Self(window as isize))
        }
    }

    pub fn handle(&self) -> *mut c_void {
        self.0 as HWND
    }

    pub fn resize(&self, width: i32, height: i32) -> bool {
        resize(self.0, width, height)
    }

    pub fn show(&self) {
        unsafe { ShowWindow(self.handle(), SW_SHOWNORMAL) };
    }

    pub fn visible(&self) -> bool {
        unsafe { IsWindowVisible(self.handle()) != 0 }
    }
}

pub(crate) fn resize(handle: isize, width: i32, height: i32) -> bool {
    if width <= 0 || height <= 0 {
        return false;
    }
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: width,
        bottom: height,
    };
    unsafe {
        AdjustWindowRectEx(&mut rect, STYLE, 0, WS_EX_TOOLWINDOW) != 0
            && SetWindowPos(
                handle as HWND,
                null_mut(),
                0,
                0,
                rect.right - rect.left,
                rect.bottom - rect.top,
                SWP_NOZORDER | SWP_NOMOVE | SWP_NOACTIVATE,
            ) != 0
    }
}

impl Drop for EditorWindow {
    fn drop(&mut self) {
        unsafe { DestroyWindow(self.handle()) };
    }
}

pub fn dispatch_messages() {
    let mut message = MSG::default();
    for _ in 0..64 {
        if unsafe { PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) } == 0 {
            break;
        }
        unsafe {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}
