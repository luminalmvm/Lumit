use super::*;

impl Broker {
    pub(crate) fn render_shared(
        &mut self,
        instance: InstanceId,
        time: f64,
        params: &ParamSnapshot,
        planes: &lumit_core::fx::registry::working::Shared,
    ) -> Result<Option<usize>, String> {
        let timing = clock();
        if self.disabled {
            return Err("the plugin is disabled for this session".into());
        }
        if lumit_core::fx::points::stepped::stopping() {
            return Err(lumit_core::fx::registry::STOPPED.to_owned());
        }
        self.wake().map_err(|e| e.to_string())?;
        let record = self
            .instances
            .get_mut(&instance)
            .ok_or("missing plugin instance")?;
        record.params.clone_from(params);
        #[cfg(windows)]
        let Some(handle) = duplicate(self.link.as_ref(), &planes.handle) else {
            report(timing, instance, time, "duplicate failed", None);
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
            #[cfg(windows)]
            handle,
            #[cfg(unix)]
            handle: Some(planes.handle.clone()),
            allocation: planes.allocation,
            stride: planes.stride,
            uuid: planes.uuid,
            offsets: planes.offsets.clone(),
        };
        match self.action(&msg, deadline, None) {
            Ok(BrokerMessage::SharedResult { plane }) => match plane {
                Ok(plane) => {
                    self.warm.insert(instance);
                    self.note_path(instance, Some(plane.api));
                    report(
                        timing,
                        instance,
                        time,
                        if plane.virtual_mapping {
                            "shared-vmm"
                        } else {
                            "shared"
                        },
                        Some(plane.api),
                    );
                    Ok(Some(plane.index as usize))
                }
                Err(reason) => {
                    report(timing, instance, time, reason, None);
                    Ok(None)
                }
            },
            Ok(BrokerMessage::Cancelled) => Err(lumit_core::fx::registry::STOPPED.to_owned()),
            Ok(_) => Err("the broker answered out of turn".into()),
            Err(Fault::Timeout) => Err("the plugin missed its deadline".into()),
            Err(Fault::Gone) => Err("the plugin stopped".into()),
            Err(Fault::Refused(why)) => Err(why),
        }
    }
}

#[cfg(windows)]
fn duplicate(link: Option<&Link>, source: &std::os::windows::io::OwnedHandle) -> Option<u64> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::{
        Foundation::{DuplicateHandle, DUPLICATE_SAME_ACCESS},
        System::Threading::GetCurrentProcess,
    };
    let process = link?.child.as_raw_handle();
    let mut handle = std::ptr::null_mut();
    let ok = unsafe {
        DuplicateHandle(
            GetCurrentProcess(),
            source.as_raw_handle(),
            process,
            &mut handle,
            0,
            0,
            DUPLICATE_SAME_ACCESS,
        )
    };
    (ok != 0).then_some(handle as u64)
}

pub(super) fn clock() -> Option<Instant> {
    static TRACE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    TRACE
        .get_or_init(|| std::env::var_os("LUMIT_OFX_TRACE").is_some_and(|s| !s.is_empty()))
        .then(Instant::now)
}

pub(super) fn report(
    start: Option<Instant>,
    instance: InstanceId,
    time: f64,
    route: impl std::fmt::Debug,
    api: Option<GpuApi>,
) {
    use std::io::Write;
    if let Some(start) = start {
        let _ = writeln!(
            std::io::stderr(),
            "OFX instance={instance:?} frame={time} route={route:?} device={api:?} broker_us={}",
            start.elapsed().as_micros()
        );
    }
}
