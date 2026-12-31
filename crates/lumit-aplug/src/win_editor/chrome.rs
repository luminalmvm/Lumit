use crate::ipc::proto::EditorChrome;
use std::cell::Cell;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{DRAWITEMSTRUCT, ODS_FOCUS, ODS_HOTLIGHT, ODS_SELECTED};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub(super) const CLOSE: usize = 1;
const STATIC: &[u16] = &[83, 116, 97, 116, 105, 99, 0];
const BUTTON: &[u16] = &[66, 117, 116, 116, 111, 110, 0];
const FONT: &[u16] = &[83, 101, 103, 111, 101, 32, 85, 73, 0];

pub(super) struct Chrome {
    palette: EditorChrome,
    title: Vec<u16>,
    content: Cell<HWND>,
    button: Cell<HWND>,
}

impl Chrome {
    pub(super) fn new(palette: EditorChrome, title: Vec<u16>) -> Self {
        Self {
            palette,
            title,
            content: Cell::new(null_mut()),
            button: Cell::new(null_mut()),
        }
    }

    pub(super) fn mount(&self, parent: HWND) -> bool {
        let label: Vec<_> = self.palette.close_label.encode_utf16().chain([0]).collect();
        let instance = unsafe { GetModuleHandleW(null()) };
        let content = unsafe {
            CreateWindowExW(
                0,
                STATIC.as_ptr(),
                null(),
                WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
                0,
                0,
                1,
                1,
                parent,
                null_mut(),
                instance,
                null(),
            )
        };
        let button = unsafe {
            CreateWindowExW(
                0,
                BUTTON.as_ptr(),
                label.as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                0,
                0,
                1,
                1,
                parent,
                CLOSE as _,
                instance,
                null(),
            )
        };
        self.content.set(content);
        self.button.set(button);
        self.layout(parent);
        !content.is_null() && !button.is_null()
    }

    pub(super) fn content(&self) -> HWND {
        self.content.get()
    }

    pub(super) fn layout(&self, window: HWND) {
        let mut area = RECT::default();
        if self.content().is_null() || unsafe { GetClientRect(window, &mut area) } == 0 {
            return;
        }
        let height = header_height(window);
        let button = scaled(window, 36);
        unsafe {
            MoveWindow(
                self.content(),
                0,
                height,
                area.right,
                (area.bottom - height).max(0),
                1,
            );
            MoveWindow(
                self.button.get(),
                (area.right - button).max(0),
                0,
                button,
                height - 1,
                1,
            );
            InvalidateRect(window, null(), 0);
        }
    }

    pub(super) fn caption_hit(&self, window: HWND, position: LPARAM) -> Option<LRESULT> {
        let mut cursor = POINT {
            x: i32::from(position as i16),
            y: i32::from((position >> 16) as i16),
        };
        let mut bounds = RECT::default();
        let header = (unsafe {
            ScreenToClient(window, &mut cursor) != 0 && GetClientRect(window, &mut bounds) != 0
        }) && cursor.y >= 0
            && cursor.y < header_height(window)
            && cursor.x >= 0
            && cursor.x < bounds.right;
        header.then_some(if cursor.x < bounds.right - scaled(window, 36) {
            HTCAPTION as LRESULT
        } else {
            HTCLIENT as LRESULT
        })
    }

    pub(super) fn paint(&self, window: HWND) {
        let mut bounds = RECT::default();
        if unsafe { GetClientRect(window, &mut bounds) } == 0 {
            return;
        }
        bounds.bottom = header_height(window);
        let mut paint = PAINTSTRUCT::default();
        let dc = unsafe { BeginPaint(window, &mut paint) };
        fill(dc, &bounds, self.palette.surface, self.palette.surface);
        fill(
            dc,
            &RECT {
                top: bounds.bottom - 1,
                ..bounds
            },
            self.palette.border,
            self.palette.surface,
        );
        let mut label = RECT {
            left: scaled(window, 12),
            right: (bounds.right - scaled(window, 42)).max(0),
            ..bounds
        };
        let font = unsafe {
            CreateFontW(
                -scaled(window, 13),
                0,
                0,
                0,
                FW_MEDIUM as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                0,
                0,
                CLEARTYPE_QUALITY as u32,
                0,
                FONT.as_ptr(),
            )
        };
        unsafe {
            let old = SelectObject(dc, font);
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, rgb(self.palette.text, self.palette.surface));
            DrawTextW(
                dc,
                self.title.as_ptr(),
                -1,
                &mut label,
                DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            SelectObject(dc, old);
            DeleteObject(font);
            EndPaint(window, &paint);
        }
    }

    pub(super) fn draw_button(&self, window: HWND, param: LPARAM) -> bool {
        let Some(draw) = (unsafe { (param as *const DRAWITEMSTRUCT).as_ref() }) else {
            return false;
        };
        if draw.hwndItem != self.button.get() {
            return false;
        }
        let bounds = draw.rcItem;
        let engaged = draw.itemState & (ODS_SELECTED | ODS_HOTLIGHT) != 0;
        let surface = if engaged {
            self.palette.pressed
        } else {
            self.palette.surface
        };
        fill(draw.hDC, &bounds, surface, self.palette.surface);
        let x = (bounds.right + bounds.left) / 2;
        let y = (bounds.bottom + bounds.top) / 2;
        let size = scaled(window, 4);
        let pen = unsafe {
            CreatePen(
                PS_SOLID,
                scaled(window, 1).max(1),
                rgb(self.palette.text, surface),
            )
        };
        unsafe {
            let old = SelectObject(draw.hDC, pen);
            MoveToEx(draw.hDC, x - size, y - size, null_mut());
            LineTo(draw.hDC, x + size + 1, y + size + 1);
            MoveToEx(draw.hDC, x - size, y + size, null_mut());
            LineTo(draw.hDC, x + size + 1, y - size - 1);
            SelectObject(draw.hDC, old);
            DeleteObject(pen);
            if draw.itemState & ODS_FOCUS != 0 {
                let focus = RECT {
                    left: bounds.left + 3,
                    top: bounds.top + 3,
                    right: bounds.right - 3,
                    bottom: bounds.bottom - 3,
                };
                DrawFocusRect(draw.hDC, &focus);
            }
        }
        true
    }
}

pub(super) fn header_height(window: HWND) -> i32 {
    scaled(window, 32)
}

fn scaled(window: HWND, units: u32) -> i32 {
    let dpi = unsafe { GetDpiForWindow(window) };
    ((units * if dpi == 0 { 96 } else { dpi } + 48) / 96) as i32
}

fn fill(dc: HDC, area: &RECT, colour: u32, background: u32) {
    unsafe {
        let brush = CreateSolidBrush(rgb(colour, background));
        FillRect(dc, area, brush);
        DeleteObject(brush);
    }
}

fn rgb(colour: u32, background: u32) -> u32 {
    let alpha = colour >> 24;
    let shift = |at: u32| {
        (((colour >> at) & 255) * alpha + ((background >> at) & 255) * (255 - alpha)) / 255
    };
    shift(16) | (shift(8) << 8) | (shift(0) << 16)
}
