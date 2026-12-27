use crate::instance::HostError;
use crate::ipc::proto::EditorPlacement;
use std::cell::Cell;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, MONITORINFO,
    MONITOR_DEFAULTTONEAREST,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

mod chrome;
use chrome::Chrome;

const CLASS: &[u16] = &[
    76, 117, 109, 105, 116, 65, 117, 100, 105, 111, 69, 100, 105, 116, 111, 114, 0,
];
const STYLE: u32 = WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN | WS_CLIPSIBLINGS;

pub struct EditorWindow {
    handle: isize,
    reference: isize,
    dpi: Cell<u32>,
    topmost: Cell<bool>,
    state: Box<WindowState>,
}

struct WindowState {
    chrome: Option<Chrome>,
    closed: Cell<bool>,
    drag: Cell<Option<POINT>>,
}

fn window_state(window: HWND) -> Option<*const WindowState> {
    let data = unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) };
    (data != 0).then_some(data as *const WindowState)
}

fn screen_point(position: LPARAM) -> POINT {
    POINT {
        x: i32::from(position as i16),
        y: i32::from((position >> 16) as i16),
    }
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
    if message == WM_NCCREATE {
        if let Some(create) = unsafe { (lparam as *const CREATESTRUCTW).as_ref() } {
            unsafe { SetWindowLongPtrW(window, GWLP_USERDATA, create.lpCreateParams as isize) };
        }
    }
    let state = window_state(window).and_then(|state| unsafe { state.as_ref() });
    if let Some(state) = state {
        match message {
            WM_NCLBUTTONDOWN if wparam == HTCAPTION as WPARAM => {
                let mut frame = RECT::default();
                if unsafe { GetWindowRect(window, &mut frame) != 0 } {
                    let pointer = screen_point(lparam);
                    unsafe { SetCapture(window) };
                    if unsafe { GetCapture() } == window {
                        state.drag.set(Some(POINT {
                            x: pointer.x - frame.left,
                            y: pointer.y - frame.top,
                        }));
                    }
                }
                return 0;
            }
            WM_MOUSEMOVE => {
                if let Some(anchor) = state.drag.get() {
                    let mut pointer = screen_point(lparam);
                    if unsafe { ClientToScreen(window, &mut pointer) } != 0 {
                        unsafe {
                            SetWindowPos(
                                window,
                                null_mut(),
                                pointer.x - anchor.x,
                                pointer.y - anchor.y,
                                0,
                                0,
                                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                            );
                        }
                    }
                    return 0;
                }
            }
            WM_LBUTTONUP | WM_CANCELMODE | WM_CLOSE => {
                if state.drag.replace(None).is_some() && (unsafe { GetCapture() } == window) {
                    unsafe { ReleaseCapture() };
                }
            }
            WM_CAPTURECHANGED => state.drag.set(None),
            _ => {}
        }
    }
    if let Some(chrome) = state.and_then(|state| state.chrome.as_ref()) {
        match message {
            WM_NCCALCSIZE => {
                if let Some(client) = unsafe { (lparam as *mut RECT).as_mut() } {
                    let top = client.top;
                    unsafe { DefWindowProcW(window, message, wparam, lparam) };
                    client.top = top;
                    return 0;
                }
            }
            WM_NCHITTEST => {
                if let Some(hit) = chrome.caption_hit(window, lparam) {
                    return hit;
                }
            }
            WM_SIZE => chrome.layout(window),
            WM_PAINT => {
                chrome.paint(window);
                return 0;
            }
            WM_DRAWITEM if chrome.draw_button(window, lparam) => return 1,
            WM_COMMAND if wparam & 0xffff == chrome::CLOSE => {
                unsafe { PostMessageW(window, WM_CLOSE, 0, 0) };
                return 0;
            }
            _ => {}
        }
    }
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
        if let Some(state) = state {
            state.closed.set(true);
        }
        unsafe {
            ShowWindow(window, SW_HIDE);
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
        let state = Box::new(WindowState {
            chrome: placement
                .chrome
                .map(|palette| Chrome::new(palette, title.clone())),
            closed: Cell::new(false),
            drag: Cell::new(None),
        });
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
                (&*state as *const WindowState).cast(),
            )
        };
        if window.is_null() {
            Err(HostError::EditorUnavailable)
        } else {
            let editor = Self {
                handle: window as isize,
                reference: placement.owner as isize,
                dpi: Cell::new(0),
                topmost: Cell::new(false),
                state,
            };
            if editor
                .state
                .chrome
                .as_ref()
                .is_some_and(|chrome| !chrome.mount(window))
            {
                return Err(HostError::EditorUnavailable);
            }
            editor.place(placement.origin);
            Ok(editor)
        }
    }

    pub fn handle(&self) -> *mut c_void {
        self.handle as HWND
    }

    pub(crate) fn content_handle(&self) -> HWND {
        self.state
            .chrome
            .as_ref()
            .map_or_else(|| self.handle(), Chrome::content)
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
        self.sync_stacking();
    }

    pub(crate) fn sync_stacking(&self) {
        let front = unsafe { GetForegroundWindow() };
        if !front.is_null() {
            self.stack_for(front);
        }
    }

    fn stack_for(&self, front: HWND) {
        let reference = self.reference as HWND;
        let mut active = 0;
        let mut owner = 0;
        unsafe {
            GetWindowThreadProcessId(front, &mut active);
            GetWindowThreadProcessId(reference, &mut owner);
        }
        let above = owner != 0
            && unsafe { IsIconic(reference) == 0 }
            && (active == owner || active == std::process::id());
        if above != self.topmost.get() {
            let order = if above { HWND_TOPMOST } else { HWND_NOTOPMOST };
            if unsafe {
                SetWindowPos(
                    self.handle(),
                    order,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                )
            } != 0
            {
                self.topmost.set(above);
            }
        }
    }

    pub fn visible(&self) -> bool {
        !self.state.closed.get() && (unsafe { IsWindow(self.handle()) } != 0)
    }

    pub fn origin(&self) -> Option<[i32; 2]> {
        self.rect().map(|rect| [rect.left, rect.top])
    }

    pub fn place(&self, origin: Option<[i32; 2]>) {
        let Some(rect) = self.rect() else { return };
        let reference = self.reference as HWND;
        let monitor = match origin {
            Some([x, y]) => unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) },
            None => unsafe {
                MonitorFromWindow(
                    if IsWindow(reference) != 0 {
                        reference
                    } else {
                        self.handle()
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
    let mut frame = RECT::default();
    let mut client = RECT::default();
    let window = handle as HWND;
    unsafe {
        if GetWindowRect(window, &mut frame) == 0 || GetClientRect(window, &mut client) == 0 {
            return false;
        }
        let header = window_state(window)
            .and_then(|state| state.as_ref())
            .and_then(|state| state.chrome.as_ref())
            .map_or(0, |_| chrome::header_height(window));
        SetWindowPos(
            window,
            null_mut(),
            0,
            0,
            width + frame.right - frame.left - client.right,
            height + header + frame.bottom - frame.top - client.bottom,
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
    dispatch_until(|| false);
}

pub fn dispatch_until(interrupt: impl Fn() -> bool) {
    let mut message = MSG::default();
    for _ in 0..64 {
        if interrupt() {
            break;
        }
        if unsafe { PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) } == 0 {
            break;
        }
        unsafe {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::proto::EditorChrome;
    use windows_sys::Win32::Graphics::Gdi::ScreenToClient;

    #[test]
    fn caption_drag_moves_the_editor_and_releases_capture() -> Result<(), HostError> {
        let editor = EditorWindow::new("Test drag", Default::default())?;
        editor.show();
        let window = editor.handle();
        let mut frame = RECT::default();
        assert_ne!(unsafe { GetWindowRect(window, &mut frame) }, 0);
        let position =
            |x: i32, y: i32| (u32::from(x as u16) | (u32::from(y as u16) << 16)) as LPARAM;
        let anchor = POINT {
            x: frame.left + 30,
            y: frame.top + 10,
        };
        unsafe {
            SendMessageW(
                window,
                WM_NCLBUTTONDOWN,
                HTCAPTION as WPARAM,
                position(anchor.x, anchor.y),
            )
        };
        assert_eq!(unsafe { GetCapture() }, window);
        let mut pointer = POINT {
            x: anchor.x + 24,
            y: anchor.y + 16,
        };
        assert_ne!(unsafe { ScreenToClient(window, &mut pointer) }, 0);
        unsafe { SendMessageW(window, WM_MOUSEMOVE, 0, position(pointer.x, pointer.y)) };
        let mut moved = RECT::default();
        assert_ne!(unsafe { GetWindowRect(window, &mut moved) }, 0);
        assert_eq!((moved.left, moved.top), (frame.left + 24, frame.top + 16));
        unsafe { SendMessageW(window, WM_LBUTTONUP, 0, 0) };
        assert!(unsafe { GetCapture() }.is_null());
        Ok(())
    }

    #[test]
    fn themed_editor_preserves_the_plugin_client_and_does_not_own_the_main_window(
    ) -> Result<(), HostError> {
        let host = EditorWindow::new("Test host", Default::default())?;
        let editor = EditorWindow::new(
            "Test editor",
            EditorPlacement {
                owner: host.handle() as usize as u64,
                chrome: Some(EditorChrome {
                    surface: 0xff202020,
                    text: 0xffeeeeee,
                    border: 0xff555555,
                    pressed: 0xff333333,
                    close_label: "Close".into(),
                }),
                ..Default::default()
            },
        )?;
        let mut client = RECT::default();
        assert!(editor.resize(423, 267));
        assert_ne!(
            unsafe { GetClientRect(editor.content_handle(), &mut client) },
            0
        );
        assert_eq!((client.right, client.bottom), (423, 267));
        editor.stack_for(host.handle());
        assert_ne!(
            unsafe { GetWindowLongPtrW(editor.handle(), GWL_EXSTYLE) } & WS_EX_TOPMOST as isize,
            0
        );
        assert!(unsafe { GetWindow(editor.handle(), GW_OWNER) }.is_null());
        unsafe { SendMessageW(editor.handle(), WM_COMMAND, chrome::CLOSE, 0) };
        dispatch_messages();
        assert!(!editor.visible());
        assert!(host.visible());
        Ok(())
    }
}
