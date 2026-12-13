use crate::instance::HostError;
use crate::ipc::proto::EditorPlacement;
use std::cell::Cell;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForWindow, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &[u16] = &[
    76, 117, 109, 105, 116, 65, 117, 100, 105, 111, 69, 100, 105, 116, 111, 114, 0,
];
const STYLE: u32 = WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN | WS_CLIPSIBLINGS;

pub struct EditorWindow {
    handle: isize,
    dpi: Cell<u32>,
}

pub fn enable_per_monitor_dpi() {
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_DPICHANGED {
        if let Some(rect) = unsafe { (lparam as *const RECT).as_ref() } {
            unsafe {
                SetWindowPos(
                    window,
                    null_mut(),
                    rect.left,
                    rect.top,
                    rect.right.saturating_sub(rect.left),
                    rect.bottom.saturating_sub(rect.top),
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
        0
    } else if message == WM_CLOSE {
        unsafe {
            let owner = GetWindow(window, GW_OWNER);
            let focused = GetForegroundWindow() == window;
            SetWindowLongPtrW(window, GWLP_USERDATA, 1);
            ShowWindow(window, SW_HIDE);
            if focused && !owner.is_null() && IsIconic(owner) == 0 {
                SetForegroundWindow(owner);
            }
        }
        0
    } else {
        unsafe { DefWindowProcW(window, message, wparam, lparam) }
    }
}

impl EditorWindow {
    pub fn new(title: &str, placement: EditorPlacement) -> Result<Self, HostError> {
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
        let owner = placement.owner as usize as HWND;
        let owner = if unsafe { IsWindow(owner) } != 0 {
            owner
        } else {
            null_mut()
        };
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
                owner,
                null_mut(),
                instance,
                null(),
            )
        };
        if window.is_null() {
            Err(HostError::EditorUnavailable)
        } else {
            let editor = Self {
                handle: window as isize,
                dpi: Cell::new(0),
            };
            editor.place(placement.origin);
            Ok(editor)
        }
    }

    pub fn handle(&self) -> *mut c_void {
        self.handle as HWND
    }

    pub fn resize(&self, width: i32, height: i32) -> bool {
        resize(self.handle, width, height)
    }

    pub(crate) fn sync_scale(&self, apply: impl FnOnce(f64)) {
        let dpi = unsafe { GetDpiForWindow(self.handle()) };
        if dpi != 0 && self.dpi.replace(dpi) != dpi {
            apply(f64::from(dpi) / 96.0);
        }
    }

    pub fn show(&self) {
        unsafe {
            ShowWindow(self.handle(), SW_SHOWNORMAL);
            SetForegroundWindow(self.handle());
        }
    }

    pub fn visible(&self) -> bool {
        unsafe {
            IsWindow(self.handle()) != 0 && GetWindowLongPtrW(self.handle(), GWLP_USERDATA) == 0
        }
    }

    pub fn origin(&self) -> Option<[i32; 2]> {
        self.rect().map(|rect| [rect.left, rect.top])
    }

    pub fn place(&self, origin: Option<[i32; 2]>) {
        let Some(rect) = self.rect() else { return };
        let owner = unsafe { GetWindow(self.handle(), GW_OWNER) };
        let monitor = match origin {
            Some([x, y]) => unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) },
            None => unsafe {
                MonitorFromWindow(
                    if owner.is_null() {
                        self.handle()
                    } else {
                        owner
                    },
                    MONITOR_DEFAULTTONEAREST,
                )
            },
        };
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
            return;
        }
        let area = info.rcWork;
        let width = rect.right.saturating_sub(rect.left);
        let height = rect.bottom.saturating_sub(rect.top);
        let right = area.right.saturating_sub(width).max(area.left);
        let bottom = area.bottom.saturating_sub(height).max(area.top);
        let [x, y] = origin.unwrap_or([
            area.left + (right - area.left) / 2,
            area.top + (bottom - area.top) / 2,
        ]);
        unsafe {
            SetWindowPos(
                self.handle(),
                null_mut(),
                x.clamp(area.left, right),
                y.clamp(area.top, bottom),
                0,
                0,
                SWP_NOZORDER | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }

    fn rect(&self) -> Option<RECT> {
        let mut rect = RECT::default();
        (unsafe { GetWindowRect(self.handle(), &mut rect) } != 0).then_some(rect)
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
    let window = handle as HWND;
    unsafe {
        let dpi = GetDpiForWindow(window);
        dpi != 0
            && AdjustWindowRectExForDpi(&mut rect, STYLE, 0, WS_EX_TOOLWINDOW, dpi) != 0
            && SetWindowPos(
                window,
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
