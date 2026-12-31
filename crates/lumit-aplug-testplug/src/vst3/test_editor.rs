use crate::PARAM_GAIN;
use std::ffi::c_void;
use vst3::Steinberg::Vst::{IComponentHandler, IComponentHandlerTrait};
use vst3::Steinberg::{
    char16, kInvalidArgument, kResultFalse, kResultOk, tresult, FIDString, IPlugFrame, IPlugView,
    IPlugViewTrait, TBool, ViewRect,
};
use vst3::{Class, ComPtr};

#[cfg(all(unix, not(target_os = "macos")))]
mod pulse;

pub(super) struct View {
    handler: ComPtr<IComponentHandler>,
    held: bool,
    #[cfg(all(unix, not(target_os = "macos")))]
    events: std::cell::RefCell<Option<ComPtr<vst3::Steinberg::Linux::IRunLoop>>>,
    #[cfg(all(unix, not(target_os = "macos")))]
    pulse: std::cell::RefCell<Option<pulse::Registration>>,
}

impl View {
    pub(super) fn new(handler: ComPtr<IComponentHandler>, held: bool) -> Self {
        Self {
            handler,
            held,
            #[cfg(all(unix, not(target_os = "macos")))]
            events: Default::default(),
            #[cfg(all(unix, not(target_os = "macos")))]
            pulse: Default::default(),
        }
    }
}

fn edit(handler: &ComPtr<IComponentHandler>, held: bool) {
    // SAFETY: the editor retains the component handler for its lifetime.
    unsafe {
        handler.beginEdit(PARAM_GAIN);
        handler.performEdit(PARAM_GAIN, 0.125);
        if !held
            && std::env::var_os("LUMIT_APLUG_TEST_NATIVE_GESTURE").as_deref()
                == Some("pulse".as_ref())
        {
            for i in 1..4096 {
                handler.performEdit(PARAM_GAIN, 0.125 + f64::from(i) * (0.25 / 4096.0));
            }
        }
        handler.performEdit(PARAM_GAIN, 0.5);
        if !held {
            handler.endEdit(PARAM_GAIN);
        }
    }
}

#[cfg(windows)]
#[link(name = "user32")]
unsafe extern "system" {
    fn SetTimer(
        window: *mut c_void,
        id: usize,
        ms: u32,
        callback: unsafe extern "system" fn(*mut c_void, u32, usize, u32),
    ) -> usize;
    fn KillTimer(window: *mut c_void, id: usize) -> i32;
    fn PeekMessageW(
        message: *mut c_void,
        window: *mut c_void,
        first: u32,
        last: u32,
        take: u32,
    ) -> i32;
    fn DispatchMessageW(message: *const c_void) -> isize;
}

#[cfg(target_os = "macos")]
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFRunLoopDefaultMode: *const c_void;
    fn CFRunLoopRunInMode(mode: *const c_void, seconds: f64, one_source: u8) -> i32;
}

#[cfg(windows)]
unsafe extern "system" fn slow_callback(window: *mut c_void, _: u32, id: usize, _: u32) {
    unsafe { KillTimer(window, id) };
    stall();
}

#[cfg(windows)]
fn turn_own_window() {
    let mut message = [0_u64; 8];
    let message = message.as_mut_ptr().cast::<c_void>();
    unsafe {
        while PeekMessageW(message, std::ptr::null_mut(), 0, 0, 1) != 0 {
            DispatchMessageW(message);
        }
    }
    std::thread::sleep(std::time::Duration::from_millis(4));
}

#[cfg(target_os = "macos")]
fn turn_own_window() {
    unsafe { CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.004, 0) };
}

#[cfg(any(windows, target_os = "macos"))]
fn stay_in_own_window(open: &std::path::Path) {
    let _ = std::fs::write(open, b"open");
    while open.exists() {
        turn_own_window();
    }
}

pub(super) fn stall() {
    if let Some(path) = std::env::var_os("LUMIT_APLUG_TEST_STALL") {
        let _ = std::fs::write(&path, b"busy");
        std::thread::sleep(std::time::Duration::from_millis(600));
        let _ = std::fs::remove_file(path);
    }
}

impl Class for View {
    type Interfaces = (IPlugView,);
}

impl IPlugViewTrait for View {
    unsafe fn isPlatformTypeSupported(&self, platform: FIDString) -> tresult {
        if platform.is_null() {
            return kInvalidArgument;
        }
        let expected = if cfg!(windows) {
            c"HWND"
        } else if cfg!(target_os = "macos") {
            c"NSView"
        } else {
            c"X11EmbedWindowID"
        };
        // SAFETY: VST3 supplies the platform as a terminated FIDString.
        if unsafe { std::ffi::CStr::from_ptr(platform) } == expected {
            kResultOk
        } else {
            kResultFalse
        }
    }

    unsafe fn attached(&self, parent: *mut c_void, _: FIDString) -> tresult {
        if parent.is_null() {
            return kInvalidArgument;
        }
        #[cfg(any(windows, target_os = "macos"))]
        if let Some(open) = std::env::var_os("LUMIT_APLUG_TEST_OWN_WINDOW") {
            stay_in_own_window(open.as_ref());
            return kResultOk;
        }
        let slow = std::env::var_os("LUMIT_APLUG_TEST_STALL").is_some();
        if slow {
            stall();
            #[cfg(windows)]
            {
                // SAFETY: the editor owns the callback and the first tick cancels the thread timer.
                unsafe { SetTimer(std::ptr::null_mut(), 0, 40, slow_callback) };
                return kResultOk;
            }
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        if slow
            || std::env::var_os("LUMIT_APLUG_TEST_NATIVE_GESTURE")
                .is_some_and(|mode| mode == "pulse")
        {
            let Some(events) = self.events.try_borrow().ok().and_then(|held| held.clone()) else {
                return kResultFalse;
            };
            let Some(reader) = pulse::Registration::open(events, self.handler.clone()) else {
                return kResultFalse;
            };
            let Ok(mut active) = self.pulse.try_borrow_mut() else {
                return kResultFalse;
            };
            *active = Some(reader);
            return kResultOk;
        }
        edit(&self.handler, self.held);
        kResultOk
    }

    unsafe fn removed(&self) -> tresult {
        #[cfg(all(unix, not(target_os = "macos")))]
        if let Ok(mut pulse) = self.pulse.try_borrow_mut() {
            pulse.take();
        }
        stall();
        kResultOk
    }

    unsafe fn onWheel(&self, _: f32) -> tresult {
        kResultFalse
    }
    unsafe fn onKeyDown(&self, _: char16, _: i16, _: i16) -> tresult {
        kResultFalse
    }
    unsafe fn onKeyUp(&self, _: char16, _: i16, _: i16) -> tresult {
        kResultFalse
    }

    unsafe fn getSize(&self, size: *mut ViewRect) -> tresult {
        let Some(size) = (unsafe { size.as_mut() }) else {
            return kInvalidArgument;
        };
        *size = ViewRect {
            left: 0,
            top: 0,
            right: 240,
            bottom: 120,
        };
        kResultOk
    }

    unsafe fn onSize(&self, _: *mut ViewRect) -> tresult {
        kResultOk
    }
    unsafe fn onFocus(&self, _: TBool) -> tresult {
        kResultOk
    }
    unsafe fn setFrame(&self, _frame: *mut IPlugFrame) -> tresult {
        #[cfg(all(unix, not(target_os = "macos")))]
        if let Ok(mut events) = self.events.try_borrow_mut() {
            // SAFETY: setFrame lends the host frame for this call and cast retains the run loop.
            *events = unsafe { vst3::ComRef::from_raw(_frame) }.and_then(|frame| frame.cast());
        }
        kResultOk
    }
    unsafe fn canResize(&self) -> tresult {
        kResultFalse
    }
    unsafe fn checkSizeConstraint(&self, _: *mut ViewRect) -> tresult {
        kResultFalse
    }
}
