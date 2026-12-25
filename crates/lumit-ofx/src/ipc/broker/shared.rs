use super::*;

impl Broker {
    pub(crate) fn render_shared(
        &mut self,
        instance: InstanceId,
        time: f64,
        params: &ParamSnapshot,
        planes: &lumit_core::fx::registry::working::Shared,
    ) -> Result<Option<usize>, String> {
        if self.disabled {
            return Err("the plugin is disabled for this session".into());
        }
        if lumit_core::fx::points::stepped::stopping() {
            return Err(lumit_core::fx::registry::STOPPED.to_owned());
        }
        self.wake().map_err(|e| e.to_string())?;
        self.instances
            .get_mut(&instance)
            .ok_or("missing plugin instance")?
            .params
            .clone_from(params);
        let Some(handle) = duplicate(self.link.as_ref(), planes.handle) else {
            return Ok(None);
        };
        self.ring.clear_cancel();
        let deadline = if self.warm.contains(&instance) {
            self.config.quirks.render_timeout
        } else {
            self.warm_up_deadline()
        };
        let msg = HostMessage::RenderShared {
            instance,
            time,
            params: params.clone(),
            width: planes.size.0,
            height: planes.size.1,
            handle,
            allocation: planes.allocation,
            stride: planes.stride,
            uuid: planes.uuid,
            offsets: planes.offsets.clone(),
        };
        match self.action(&msg, deadline, None) {
            Ok(BrokerMessage::SharedResult { plane }) => {
                if plane.is_some() {
                    self.warm.insert(instance);
                    self.note_path(instance, Some(GpuApi::Cuda));
                }
                Ok(plane.map(|p| p as usize))
            }
            Ok(BrokerMessage::Cancelled) => Err(lumit_core::fx::registry::STOPPED.to_owned()),
            Ok(_) => Err("the broker answered out of turn".into()),
            Err(Fault::Timeout) => Err("the plugin missed its deadline".into()),
            Err(Fault::Gone) => Err("the plugin stopped".into()),
            Err(Fault::Refused(why)) => Err(why),
        }
    }
}

#[cfg(windows)]
fn duplicate(link: Option<&Link>, source: usize) -> Option<u64> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::{
        Foundation::{DuplicateHandle, DUPLICATE_SAME_ACCESS},
        System::Threading::GetCurrentProcess,
    };
    let process = link?.child.process.as_raw_handle();
    let mut handle = std::ptr::null_mut();
    let ok = unsafe {
        DuplicateHandle(
            GetCurrentProcess(),
            source as _,
            process,
            &mut handle,
            0,
            0,
            DUPLICATE_SAME_ACCESS,
        )
    };
    (ok != 0).then_some(handle as u64)
}

#[cfg(not(windows))]
fn duplicate(_: Option<&Link>, _: usize) -> Option<u64> {
    None
}
