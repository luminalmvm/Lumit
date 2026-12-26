use super::edit;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use vst3::Steinberg::Linux::{
    IEventHandler, IEventHandlerTrait, IRunLoop, IRunLoopTrait, ITimerHandler, ITimerHandlerTrait,
};
use vst3::Steinberg::{kResultOk, Vst::IComponentHandler};
use vst3::{Class, ComPtr, ComWrapper};

struct Pulse {
    reader: UnixStream,
    writer: UnixStream,
    handler: ComPtr<IComponentHandler>,
    fired: AtomicBool,
}

impl Class for Pulse {
    type Interfaces = (ITimerHandler, IEventHandler);
}

impl ITimerHandlerTrait for Pulse {
    unsafe fn onTimer(&self) {
        if !self.fired.swap(true, Ordering::Relaxed) {
            let _ = (&self.writer).write_all(&[1]);
        }
    }
}

impl IEventHandlerTrait for Pulse {
    unsafe fn onFDIsSet(&self, fd: i32) {
        if fd == self.reader.as_raw_fd() && (&self.reader).read_exact(&mut [0]).is_ok() {
            if std::env::var_os("LUMIT_APLUG_TEST_STALL").is_some() {
                super::stall();
            } else {
                edit(&self.handler, false);
            }
        }
    }
}

pub(super) struct Registration {
    events: ComPtr<IRunLoop>,
    timer: ComPtr<ITimerHandler>,
    reader: ComPtr<IEventHandler>,
}

impl Registration {
    pub(super) fn open(
        events: ComPtr<IRunLoop>,
        handler: ComPtr<IComponentHandler>,
    ) -> Option<Self> {
        let (reader, writer) = UnixStream::pair().ok()?;
        reader.set_nonblocking(true).ok()?;
        let fd = reader.as_raw_fd();
        let pulse = ComWrapper::new(Pulse {
            reader,
            writer,
            handler,
            fired: AtomicBool::new(false),
        });
        let timer = pulse.to_com_ptr::<ITimerHandler>()?;
        let reader = pulse.to_com_ptr::<IEventHandler>()?;
        // SAFETY: the registration holds both handlers and the file until they are explicitly removed.
        unsafe {
            if events.registerEventHandler(reader.as_ptr(), fd) != kResultOk {
                return None;
            }
            if events.registerTimer(timer.as_ptr(), 40) != kResultOk {
                events.unregisterEventHandler(reader.as_ptr());
                return None;
            }
        }
        Some(Self {
            events,
            timer,
            reader,
        })
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        // SAFETY: the same retained COM pointers were registered in open.
        unsafe {
            self.events.unregisterTimer(self.timer.as_ptr());
            self.events.unregisterEventHandler(self.reader.as_ptr());
        }
    }
}
