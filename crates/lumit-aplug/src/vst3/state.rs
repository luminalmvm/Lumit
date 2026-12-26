use super::{join_state, split_state, Vst3Instance};
use crate::{instance::HostError, process::ParamEvent};
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use vst3::Steinberg::Vst::{IComponentTrait, IEditControllerTrait};
use vst3::Steinberg::{kInvalidArgument, kResultOk, tresult, IBStream, IBStreamTrait};
use vst3::{Class, ComWrapper};

impl Vst3Instance {
    pub(crate) fn settle(&self) {
        let state = ComWrapper::new(Stream::default());
        let (Some(controller), Some(pointer)) = (&self.controller, state.to_com_ptr::<IBStream>())
        else {
            return;
        };
        // SAFETY: the plugin's own functions, on its two live halves, with a
        // stream that outlives both calls, outside a block.
        unsafe {
            if self.component.getState(pointer.as_ptr()) == kResultOk {
                state.rewind();
                controller.setComponentState(pointer.as_ptr());
            }
        }
    }

    /// Hand both halves the blob the project saved.
    ///
    /// The blob is the two VST3 streams, length-prefixed
    /// ([`split_state`]): the processor's, then the controller's. **Both** are
    /// delivered — the processor gets its own, and the controller gets the
    /// processor's through `setComponentState` as well as its own through
    /// `setState`. Skipping the middle one is §9's first trap: the knobs and the
    /// sound then disagree after a reload.
    ///
    /// # Errors
    ///
    /// [`HostError::WhileProcessing`] mid-stream, and
    /// [`HostError::StateRefused`] when the component will not take the blob.
    pub fn load_state(&mut self, bytes: &[u8]) -> Result<(), HostError> {
        if self.processing {
            return Err(HostError::WhileProcessing);
        }
        let (processor_state, controller_state) = split_state(bytes);
        let stream = ComWrapper::new(Stream::over(processor_state.to_vec()));
        let pointer = stream
            .to_com_ptr::<IBStream>()
            .ok_or(HostError::StateRefused)?;
        // SAFETY: the plugin's own function, with a stream that outlives the
        // call, while the plugin is deactivated.
        if unsafe { self.component.setState(pointer.as_ptr()) } != kResultOk {
            return Err(HostError::StateRefused);
        }
        self.applied.clear();
        {
            self.audio = Default::default();
        }
        if let Some(controller) = self.controller.as_ref() {
            stream.rewind();
            // SAFETY: as above — the controller reads the *processor's* blob so
            // that the two halves agree.
            unsafe { controller.setComponentState(pointer.as_ptr()) };
            let own = ComWrapper::new(Stream::over(controller_state.to_vec()));
            if let Some(pointer) = own.to_com_ptr::<IBStream>() {
                // SAFETY: as above, with the controller's own blob.
                unsafe { controller.setState(pointer.as_ptr()) };
            }
        }
        Ok(())
    }

    /// The blob to write into the `.lum`: both halves, length-prefixed. Never
    /// parsed, always round-tripped (§4).
    ///
    /// # Errors
    ///
    /// [`HostError::StateUnsaved`] when the component will not save.
    pub fn save_state(&self) -> Result<Vec<u8>, HostError> {
        let processor_state = ComWrapper::new(Stream::default());
        let pointer = processor_state
            .to_com_ptr::<IBStream>()
            .ok_or(HostError::StateUnsaved)?;
        // SAFETY: the plugin's own function, with a stream that outlives the
        // call, on the host's control thread.
        if unsafe { self.component.getState(pointer.as_ptr()) } != kResultOk {
            return Err(HostError::StateUnsaved);
        }
        let mut controller_bytes = Vec::new();
        if let Some(controller) = self.controller.as_ref() {
            let own = ComWrapper::new(Stream::default());
            if let Some(pointer) = own.to_com_ptr::<IBStream>() {
                // SAFETY: as above.
                if unsafe { controller.getState(pointer.as_ptr()) } == kResultOk {
                    controller_bytes = own.taken();
                }
            }
        }
        Ok(join_state(&processor_state.taken(), &controller_bytes))
    }

    /// Remember the project's values, and put them on the controller so that its
    /// own saved state agrees with them.
    ///
    /// This is VST3's stand-in for CLAP's `params.flush`, and it runs at the
    /// same moment: after the state, because a saved blob is last year's answer
    /// and the project's keyframes are this year's.
    ///
    /// # Errors
    ///
    /// [`HostError::WhileProcessing`] mid-stream.
    pub fn flush_params(&mut self, events: &[ParamEvent]) -> Result<(), HostError> {
        if self.processing {
            return Err(HostError::WhileProcessing);
        }
        for event in events {
            if let Some(slot) = self.initial.iter_mut().find(|(id, _)| *id == event.id) {
                slot.1 = event.value;
            } else {
                self.initial.push((event.id, event.value));
            }
            if let Some(controller) = self.controller.as_ref() {
                // SAFETY: the controller's own functions, on a live controller,
                // outside a block.
                unsafe {
                    let normalised = controller.plainParamToNormalized(event.id, event.value);
                    controller.setParamNormalized(event.id, normalised);
                }
            }
        }
        Ok(())
    }
}

#[derive(Default)]
struct Stream {
    bytes: RefCell<Vec<u8>>,
    at: Cell<i64>,
}

impl Stream {
    fn over(bytes: Vec<u8>) -> Self {
        Self {
            bytes: RefCell::new(bytes),
            at: Cell::new(0),
        }
    }
}

trait Rewind {
    fn rewind(&self);
    fn taken(&self) -> Vec<u8>;
}

impl Rewind for ComWrapper<Stream> {
    fn rewind(&self) {
        self.at.set(0);
    }

    fn taken(&self) -> Vec<u8> {
        self.bytes
            .try_borrow()
            .map(|bytes| bytes.clone())
            .unwrap_or_default()
    }
}

impl Class for Stream {
    type Interfaces = (IBStream,);
}

impl IBStreamTrait for Stream {
    unsafe fn read(&self, buffer: *mut c_void, num_bytes: i32, read: *mut i32) -> tresult {
        if buffer.is_null() || num_bytes < 0 {
            return kInvalidArgument;
        }
        let Ok(bytes) = self.bytes.try_borrow() else {
            return kInvalidArgument;
        };
        let at = usize::try_from(self.at.get()).unwrap_or(usize::MAX);
        let left = bytes.len().saturating_sub(at);
        let wanted = usize::try_from(num_bytes).unwrap_or(0).min(left);
        if wanted > 0 {
            // SAFETY: `wanted` bytes remain in the blob and the caller
            // guarantees the buffer holds them.
            unsafe {
                std::ptr::copy_nonoverlapping(bytes.as_ptr().add(at), buffer.cast::<u8>(), wanted);
            }
        }
        self.at.set(
            self.at
                .get()
                .saturating_add(i64::try_from(wanted).unwrap_or(0)),
        );
        if !read.is_null() {
            // SAFETY: the caller guarantees a writable count.
            unsafe { *read = i32::try_from(wanted).unwrap_or(0) };
        }
        kResultOk
    }

    unsafe fn write(&self, buffer: *mut c_void, num_bytes: i32, written: *mut i32) -> tresult {
        if buffer.is_null() || num_bytes < 0 {
            return kInvalidArgument;
        }
        let Ok(mut bytes) = self.bytes.try_borrow_mut() else {
            return kInvalidArgument;
        };
        let count = usize::try_from(num_bytes).unwrap_or(0);
        // A plugin in a loop must not fill our memory (docs/12 §2.3), the same
        // ceiling the CLAP stream carries.
        const CAP: usize = 64 * 1024 * 1024;
        if bytes.len().saturating_add(count) > CAP {
            return kInvalidArgument;
        }
        // SAFETY: the caller guarantees `count` readable bytes.
        let incoming = unsafe { std::slice::from_raw_parts(buffer.cast::<u8>(), count) };
        let at = usize::try_from(self.at.get()).unwrap_or(usize::MAX);
        if at > bytes.len() {
            bytes.resize(at, 0);
        }
        let end = at.saturating_add(count);
        if end > bytes.len() {
            bytes.resize(end, 0);
        }
        if let Some(slot) = bytes.get_mut(at..end) {
            slot.copy_from_slice(incoming);
        }
        self.at.set(i64::try_from(end).unwrap_or(i64::MAX));
        if !written.is_null() {
            // SAFETY: the caller guarantees a writable count.
            unsafe { *written = i32::try_from(count).unwrap_or(0) };
        }
        kResultOk
    }

    unsafe fn seek(&self, pos: i64, mode: i32, result: *mut i64) -> tresult {
        let Ok(bytes) = self.bytes.try_borrow() else {
            return kInvalidArgument;
        };
        const SET: i32 = 0;
        const CUR: i32 = 1;
        const END: i32 = 2;
        let base = match mode {
            SET => 0,
            CUR => self.at.get(),
            END => i64::try_from(bytes.len()).unwrap_or(i64::MAX),
            _ => return kInvalidArgument,
        };
        let at = base.saturating_add(pos).max(0);
        self.at.set(at);
        if !result.is_null() {
            // SAFETY: the caller guarantees a writable position.
            unsafe { *result = at };
        }
        kResultOk
    }

    unsafe fn tell(&self, pos: *mut i64) -> tresult {
        if pos.is_null() {
            return kInvalidArgument;
        }
        // SAFETY: the caller guarantees a writable position.
        unsafe { *pos = self.at.get() };
        kResultOk
    }
}
