use crate::PARAM_GAIN;
use std::ffi::c_void;
use vst3::Steinberg::Vst::{IComponentHandler, IComponentHandlerTrait};
use vst3::Steinberg::{
    char16, kInvalidArgument, kResultFalse, kResultOk, tresult, FIDString, IPlugFrame, IPlugView,
    IPlugViewTrait, TBool, ViewRect,
};
use vst3::{Class, ComPtr};

pub(super) struct View(pub ComPtr<IComponentHandler>, pub bool);

#[link(name = "user32")]
unsafe extern "system" {
    fn SetTimer(
        window: *mut c_void,
        id: usize,
        ms: u32,
        callback: unsafe extern "system" fn(*mut c_void, u32, usize, u32),
    ) -> usize;
    fn KillTimer(window: *mut c_void, id: usize) -> i32;
}

unsafe extern "system" fn slow_callback(window: *mut c_void, _: u32, id: usize, _: u32) {
    unsafe { KillTimer(window, id) };
    stall();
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
    unsafe fn isPlatformTypeSupported(&self, _: FIDString) -> tresult {
        kResultOk
    }

    unsafe fn attached(&self, _: *mut c_void, _: FIDString) -> tresult {
        if std::env::var_os("LUMIT_APLUG_TEST_STALL").is_some() {
            stall();
            unsafe { SetTimer(std::ptr::null_mut(), 0, 40, slow_callback) };
            return kResultOk;
        }
        unsafe {
            self.0.beginEdit(PARAM_GAIN);
            self.0.performEdit(PARAM_GAIN, 0.125);
            self.0.performEdit(PARAM_GAIN, 0.5);
            if !self.1 {
                self.0.endEdit(PARAM_GAIN);
            }
        }
        kResultOk
    }

    unsafe fn removed(&self) -> tresult {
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
    unsafe fn setFrame(&self, _: *mut IPlugFrame) -> tresult {
        kResultOk
    }
    unsafe fn canResize(&self) -> tresult {
        kResultFalse
    }
    unsafe fn checkSizeConstraint(&self, _: *mut ViewRect) -> tresult {
        kResultFalse
    }
}
