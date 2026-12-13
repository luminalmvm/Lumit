use std::sync::atomic::{AtomicBool, Ordering};
use vst3::Class;
use vst3::Steinberg::Vst::{IComponentHandler, IComponentHandlerTrait, ParamID, ParamValue};
use vst3::Steinberg::{kResultOk, tresult};

use crate::gestures::{Edit, MAX_EVENTS};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use vst3::Steinberg::Vst::{IComponentHandler2, IComponentHandler2Trait};

pub(super) struct Handler {
    pub(super) restart: AtomicBool,
    pub(super) invalidated: AtomicBool,
    edits: SyncSender<Edit>,
}

impl Handler {
    pub(super) fn new() -> (Self, Receiver<Edit>) {
        let (edits, receiver) = sync_channel(MAX_EVENTS);
        (
            Self {
                restart: AtomicBool::new(false),
                invalidated: AtomicBool::new(false),
                edits,
            },
            receiver,
        )
    }
}

impl Class for Handler {
    type Interfaces = (IComponentHandler, IComponentHandler2);
}

impl IComponentHandlerTrait for Handler {
    unsafe fn beginEdit(&self, id: ParamID) -> tresult {
        let _ = self.edits.try_send(Edit::Begin(id));
        let _ = id;
        kResultOk
    }

    unsafe fn performEdit(&self, id: ParamID, value: ParamValue) -> tresult {
        let _ = self
            .edits
            .try_send(Edit::Value(id, value, std::time::Instant::now()));
        let _ = (id, value);
        kResultOk
    }

    unsafe fn endEdit(&self, id: ParamID) -> tresult {
        let _ = self.edits.try_send(Edit::End(id));
        let _ = id;
        kResultOk
    }

    unsafe fn restartComponent(&self, flags: i32) -> tresult {
        self.restart.store(true, Ordering::Relaxed);
        self.invalidated.store(true, Ordering::Release);
        if flags & vst3::Steinberg::Vst::RestartFlags_::kParamValuesChanged != 0 {
            let _ = self
                .edits
                .try_send(Edit::ReadValues(std::time::Instant::now()));
        }
        let _ = flags;
        kResultOk
    }
}

impl IComponentHandler2Trait for Handler {
    unsafe fn setDirty(&self, state: u8) -> tresult {
        if state != 0 {
            let _ = self.edits.try_send(Edit::Dirty);
        }
        kResultOk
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
