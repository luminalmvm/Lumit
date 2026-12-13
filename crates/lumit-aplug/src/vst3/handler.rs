use std::sync::atomic::{AtomicBool, Ordering};
use vst3::Class;
use vst3::Steinberg::Vst::{IComponentHandler, IComponentHandlerTrait, ParamID, ParamValue};
use vst3::Steinberg::{kResultOk, tresult};

#[cfg(windows)]
use crate::gestures::{Edit, MAX_EVENTS};
#[cfg(windows)]
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
#[cfg(windows)]
use vst3::Steinberg::Vst::{IComponentHandler2, IComponentHandler2Trait};

#[cfg_attr(not(windows), derive(Default))]
pub(super) struct Handler {
    pub(super) restart: AtomicBool,
    #[cfg(windows)]
    pub(super) invalidated: AtomicBool,
    #[cfg(windows)]
    edits: SyncSender<Edit>,
}

#[cfg(windows)]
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
    #[cfg(windows)]
    type Interfaces = (IComponentHandler, IComponentHandler2);
    #[cfg(not(windows))]
    type Interfaces = (IComponentHandler,);
}

impl IComponentHandlerTrait for Handler {
    unsafe fn beginEdit(&self, id: ParamID) -> tresult {
        #[cfg(windows)]
        let _ = self.edits.try_send(Edit::Begin(id));
        let _ = id;
        kResultOk
    }

    unsafe fn performEdit(&self, id: ParamID, value: ParamValue) -> tresult {
        #[cfg(windows)]
        let _ = self
            .edits
            .try_send(Edit::Value(id, value, std::time::Instant::now()));
        let _ = (id, value);
        kResultOk
    }

    unsafe fn endEdit(&self, id: ParamID) -> tresult {
        #[cfg(windows)]
        let _ = self.edits.try_send(Edit::End(id));
        let _ = id;
        kResultOk
    }

    unsafe fn restartComponent(&self, flags: i32) -> tresult {
        self.restart.store(true, Ordering::Relaxed);
        #[cfg(windows)]
        self.invalidated.store(true, Ordering::Release);
        #[cfg(windows)]
        if flags & vst3::Steinberg::Vst::RestartFlags_::kParamValuesChanged != 0 {
            let _ = self
                .edits
                .try_send(Edit::ReadValues(std::time::Instant::now()));
        }
        let _ = flags;
        kResultOk
    }
}

#[cfg(windows)]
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
