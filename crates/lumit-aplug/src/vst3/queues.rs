use std::cell::{Cell, RefCell};
use vst3::Steinberg::Vst::{
    IParamValueQueue, IParamValueQueueTrait, IParameterChanges, IParameterChangesTrait, ParamID,
    ParamValue,
};
use vst3::Steinberg::{kInvalidArgument, kResultOk, tresult};
use vst3::{Class, ComWrapper};

#[derive(Default)]
struct Queue {
    id: Cell<u32>,
    points: RefCell<Vec<(i32, f64)>>,
}

impl Class for Queue {
    type Interfaces = (IParamValueQueue,);
}

impl IParamValueQueueTrait for Queue {
    unsafe fn getParameterId(&self) -> ParamID {
        self.id.get()
    }

    unsafe fn getPointCount(&self) -> i32 {
        self.points
            .try_borrow()
            .map_or(0, |points| i32::try_from(points.len()).unwrap_or(0))
    }

    unsafe fn getPoint(&self, index: i32, offset: *mut i32, value: *mut ParamValue) -> tresult {
        let Ok(points) = self.points.try_borrow() else {
            return kInvalidArgument;
        };
        let Some(point) = usize::try_from(index).ok().and_then(|at| points.get(at)) else {
            return kInvalidArgument;
        };
        if offset.is_null() || value.is_null() {
            return kInvalidArgument;
        }
        // SAFETY: the caller guarantees both are writable.
        unsafe {
            *offset = point.0;
            *value = point.1;
        }
        kResultOk
    }

    unsafe fn addPoint(&self, offset: i32, value: ParamValue, index: *mut i32) -> tresult {
        let Ok(mut points) = self.points.try_borrow_mut() else {
            return kInvalidArgument;
        };
        points.push((offset, value));
        if !index.is_null() {
            // SAFETY: the caller guarantees a writable index.
            unsafe { *index = i32::try_from(points.len().saturating_sub(1)).unwrap_or(0) };
        }
        kResultOk
    }
}

#[derive(Default)]
pub(super) struct Changes {
    queues: RefCell<Vec<ComWrapper<Queue>>>,
    live: Cell<usize>,
}

pub(super) const MAX_QUEUES: usize = 4096;

impl Class for Changes {
    type Interfaces = (IParameterChanges,);
}

impl Changes {
    pub(super) fn is_empty(&self) -> bool {
        self.live.get() == 0
    }

    pub(super) fn reset(&self) {
        let live = self.live.replace(0);
        if let Ok(queues) = self.queues.try_borrow() {
            for queue in queues.iter().take(live) {
                if let Ok(mut points) = queue.points.try_borrow_mut() {
                    points.clear();
                }
            }
        }
    }

    pub(super) fn point(&self, id: u32, offset: i32, normalised: f64) {
        let Some(at) = self.ensure(id) else {
            return;
        };
        let Ok(queues) = self.queues.try_borrow() else {
            return;
        };
        if let Some(queue) = queues.get(at) {
            if let Ok(mut points) = queue.points.try_borrow_mut() {
                points.push((offset, normalised));
            }
        }
    }

    fn ensure(&self, id: u32) -> Option<usize> {
        let mut queues = self.queues.try_borrow_mut().ok()?;
        let live = self.live.get();
        let existing = queues
            .iter()
            .take(live)
            .position(|queue| queue.id.get() == id);
        let at = match existing {
            Some(at) => at,
            None => {
                if live >= MAX_QUEUES {
                    return None;
                }
                if queues.len() <= live {
                    queues.push(ComWrapper::new(Queue::default()));
                }
                if let Some(queue) = queues.get(live) {
                    queue.id.set(id);
                }
                self.live.set(live.saturating_add(1));
                live
            }
        };
        Some(at)
    }

    pub(super) fn for_latest(&self, mut change: impl FnMut(u32, f64)) {
        let Ok(queues) = self.queues.try_borrow() else {
            return;
        };
        for queue in queues.iter().take(self.live.get()) {
            if let Some((_, value)) = queue
                .points
                .try_borrow()
                .ok()
                .and_then(|points| points.last().copied())
            {
                change(queue.id.get(), value);
            }
        }
    }
}

impl IParameterChangesTrait for Changes {
    unsafe fn getParameterCount(&self) -> i32 {
        i32::try_from(self.live.get()).unwrap_or(0)
    }

    unsafe fn getParameterData(&self, index: i32) -> *mut IParamValueQueue {
        let Ok(queues) = self.queues.try_borrow() else {
            return std::ptr::null_mut();
        };
        let Some(at) = usize::try_from(index)
            .ok()
            .filter(|at| *at < self.live.get())
        else {
            return std::ptr::null_mut();
        };
        queues.get(at).map_or(std::ptr::null_mut(), |queue| {
            queue
                .as_com_ref::<IParamValueQueue>()
                .map_or(std::ptr::null_mut(), |reference| reference.as_ptr())
        })
    }

    unsafe fn addParameterData(
        &self,
        id: *const ParamID,
        index: *mut i32,
    ) -> *mut IParamValueQueue {
        let (Some(id), Some(index)) = (unsafe { id.as_ref() }, unsafe { index.as_mut() }) else {
            return std::ptr::null_mut();
        };
        let Some(at) = self.ensure(*id).and_then(|at| i32::try_from(at).ok()) else {
            return std::ptr::null_mut();
        };
        *index = at;
        unsafe { self.getParameterData(at) }
    }
}
