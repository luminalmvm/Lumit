use crate::gestures::{Edit, EditorEvents};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use vst3::Class;
use vst3::Steinberg::Vst::{
    IComponentHandler, IComponentHandler2, IComponentHandler2Trait, IComponentHandlerTrait,
    ParamID, ParamValue, RestartFlags_,
};
use vst3::Steinberg::{kResultFalse, kResultOk, tresult};

#[derive(Default)]
pub(super) struct Handler {
    pub(super) restart: AtomicBool,
    pub(super) invalidated: AtomicBool,
    events: Mutex<EditorEvents>,
}

impl Handler {
    fn send(&self, edit: Edit) -> tresult {
        crate::callback(kResultFalse, || {
            if self
                .events
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(edit)
            {
                kResultOk
            } else {
                kResultFalse
            }
        })
    }

    pub(super) fn take_edits(&self, to: &mut EditorEvents) {
        let mut events = self.events.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::swap(&mut *events, to);
    }
}

impl Class for Handler {
    type Interfaces = (IComponentHandler, IComponentHandler2);
}

impl IComponentHandlerTrait for Handler {
    unsafe fn beginEdit(&self, id: ParamID) -> tresult {
        self.send(Edit::Begin(id))
    }

    unsafe fn performEdit(&self, id: ParamID, value: ParamValue) -> tresult {
        self.send(Edit::Value(id, value, std::time::Instant::now()))
    }

    unsafe fn endEdit(&self, id: ParamID) -> tresult {
        self.send(Edit::End(id))
    }

    unsafe fn restartComponent(&self, flags: i32) -> tresult {
        self.restart.store(true, Ordering::Relaxed);
        self.invalidated.store(true, Ordering::Release);
        if flags & RestartFlags_::kParamValuesChanged != 0 {
            self.send(Edit::ReadValues(std::time::Instant::now()))
        } else {
            kResultOk
        }
    }
}

impl IComponentHandler2Trait for Handler {
    unsafe fn setDirty(&self, state: u8) -> tresult {
        if state != 0 {
            self.send(Edit::Dirty)
        } else {
            kResultOk
        }
    }

    unsafe fn requestOpenEditor(&self, _name: *const std::ffi::c_char) -> tresult {
        vst3::Steinberg::kNotImplemented
    }

    unsafe fn startGroupEdit(&self) -> tresult {
        vst3::Steinberg::kNotImplemented
    }

    unsafe fn finishGroupEdit(&self) -> tresult {
        vst3::Steinberg::kNotImplemented
    }
}
