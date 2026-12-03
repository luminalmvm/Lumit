use crate::{GpuContext, GpuError};
use ash::vk::Handle;
use std::ffi::{c_char, c_void};
use std::sync::{Arc, Mutex, Weak};

// The native shell holds the strong reference. A headless export or test
// creates its own device when there is no shell in this process.
static DESKTOP: Mutex<Weak<Mutex<GpuContext>>> = Mutex::new(Weak::new());

pub(crate) fn existing() -> Option<GpuContext> {
    let owner = DESKTOP.lock().ok()?.upgrade()?;
    let ctx = owner.lock().ok()?;
    (!ctx.device_lost()).then(|| ctx.clone_handle())
}

#[repr(C)]
pub struct DesktopDeviceInfo {
    instance: *mut c_void,
    physical: *mut c_void,
    device: *mut c_void,
    queue: *mut c_void,
    family: u32,
    instance_extension_count: u32,
    instance_extensions: *const *const c_char,
    device_extension_count: u32,
    device_extensions: *const *const c_char,
}

pub struct DesktopDevice {
    _owner: Arc<Mutex<GpuContext>>,
    _instance_extensions: Vec<*const c_char>,
    _device_extensions: Vec<*const c_char>,
    pub info: DesktopDeviceInfo,
}

impl DesktopDevice {
    pub fn open() -> Result<Self, GpuError> {
        let mut entry = DESKTOP
            .lock()
            .map_err(|_| GpuError::Device("desktop device registry unavailable".into()))?;
        let owner = match entry.upgrade() {
            Some(owner) => owner,
            None => Arc::new(Mutex::new(GpuContext::headless_unshared()?)),
        };
        let ctx = owner
            .lock()
            .map_err(|_| GpuError::Device("desktop device unavailable".into()))?;
        let queues = ctx
            .video_queues
            .as_ref()
            .ok_or_else(|| GpuError::Device("no native Vulkan presentation queue".into()))?;
        let q = queues
            .presentation_queue
            .ok_or_else(|| GpuError::Device("no independent presentation queue".into()))?;
        // SAFETY: queue q was requested when this device was created and is
        // reserved exclusively for the shell. The owner outlives these handles.
        #[allow(unsafe_code)]
        let (info, iext, dext) = unsafe {
            ctx.device
                .as_hal::<wgpu::hal::api::Vulkan, _, _>(|device| {
                    let device =
                        device.ok_or_else(|| GpuError::Device("Vulkan device lost".into()))?;
                    let instance = device.shared_instance();
                    let iext: Vec<_> = instance
                        .extensions()
                        .iter()
                        .map(|name| name.as_ptr())
                        .collect();
                    let dext: Vec<_> = device
                        .enabled_device_extensions()
                        .iter()
                        .map(|name| name.as_ptr())
                        .collect();
                    let handle = |v: u64| v as usize as *mut c_void;
                    let info = DesktopDeviceInfo {
                        instance: handle(instance.raw_instance().handle().as_raw()),
                        physical: handle(device.raw_physical_device().as_raw()),
                        device: handle(device.raw_device().handle().as_raw()),
                        queue: handle(
                            device
                                .raw_device()
                                .get_device_queue(queues.graphics_family, q)
                                .as_raw(),
                        ),
                        family: queues.graphics_family,
                        instance_extension_count: iext.len() as u32,
                        instance_extensions: iext.as_ptr(),
                        device_extension_count: dext.len() as u32,
                        device_extensions: dext.as_ptr(),
                    };
                    Ok::<_, GpuError>((info, iext, dext))
                })?
        };
        drop(ctx);
        *entry = Arc::downgrade(&owner);
        Ok(Self {
            _owner: owner,
            _instance_extensions: iext,
            _device_extensions: dext,
            info,
        })
    }
}
