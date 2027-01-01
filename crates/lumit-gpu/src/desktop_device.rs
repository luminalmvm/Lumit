use crate::{GpuContext, GpuError};
use ash::vk::Handle;
use std::ffi::{c_char, c_void};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

static DESKTOP: Mutex<Weak<Mutex<GpuContext>>> = Mutex::new(Weak::new());
static WINDOW: AtomicU64 = AtomicU64::new(0);

/// Whether the window can draw a picture made on `device`, a raw `VkDevice`.
/// A renderer rebuilt after the card stopped answering is on a device of its
/// own while the window is still on the old one.
#[must_use]
pub fn window_draws_on(device: u64) -> bool {
    let window = WINDOW.load(Ordering::Acquire);
    window == 0 || window == device
}

#[must_use]
pub fn window_draws(ctx: &GpuContext) -> bool {
    #[allow(unsafe_code)]
    // SAFETY: the handle is only compared.
    unsafe {
        ctx.device.as_hal::<wgpu::hal::api::Vulkan, _, _>(|device| {
            device.is_none_or(|device| window_draws_on(device.raw_device().handle().as_raw()))
        })
    }
}

pub(crate) fn existing() -> Option<GpuContext> {
    let owner = DESKTOP.lock().ok()?.upgrade()?;
    let mut ctx = owner.lock().ok()?;
    if ctx.device_lost() {
        *ctx = ctx.reopened()?;
    }
    let ledger = lumit_budget::Ledger::with_budgets(
        ctx.ledger().budget(lumit_budget::Tier::Vram),
        ctx.ledger().budget(lumit_budget::Tier::Ram),
    );
    ledger.join_process();
    Some(GpuContext {
        ledger,
        over_budget: Arc::new(ctx.over_budget.for_renderer()),
        scratch: Default::default(),
        staging: Default::default(),
        submits: Default::default(),
        ..ctx.clone_handle()
    })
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
    queue_lock: *const c_void,
    acquire_queue: extern "C" fn(*const c_void),
    release_queue: extern "C" fn(*const c_void),
}

pub struct DesktopDevice {
    _owner: Arc<Mutex<GpuContext>>,
    _pipeline_cache: Option<Arc<crate::pipeline_cache::desktop::Session>>,
    _instance_extensions: Vec<*const c_char>,
    _device_extensions: Vec<*const c_char>,
    pub info: DesktopDeviceInfo,
}

impl DesktopDevice {
    pub fn open(cache_directory: Option<PathBuf>) -> Result<Self, GpuError> {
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
        let dedicated = ctx.video_queues.as_ref().and_then(|queues| {
            queues
                .presentation_queue
                .map(|q| (queues.graphics_family, q))
        });
        #[allow(unsafe_code)]
        let (info, iext, dext, cache_key) = unsafe {
            ctx.device
                .as_hal::<wgpu::hal::api::Vulkan, _, _>(|device| {
                    let device =
                        device.ok_or_else(|| GpuError::Device("Vulkan device lost".into()))?;
                    let fence = wgpu::hal::Device::create_fence(device)
                        .map_err(|e| GpuError::Device(format!("Vulkan Viewer fence: {e:?}")))?;
                    let timeline = matches!(&fence, wgpu::hal::vulkan::Fence::TimelineSemaphore(_));
                    wgpu::hal::Device::destroy_fence(device, fence);
                    if !timeline {
                        return Err(GpuError::Device("Vulkan timeline unavailable".into()));
                    }
                    let instance = device.shared_instance();
                    let properties = instance
                        .raw_instance()
                        .get_physical_device_properties(device.raw_physical_device());
                    let cache_uuid: String = properties
                        .pipeline_cache_uuid
                        .iter()
                        .map(|byte| format!("{byte:02x}"))
                        .collect();
                    let cache_key = format!(
                        "{:04x}-{:04x}-{:08x}-{cache_uuid}",
                        properties.vendor_id, properties.device_id, properties.driver_version,
                    );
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
                    let shared_lock: &wgpu::hal::vulkan::ExternalQueueLock =
                        device.share_queue_with_embedder();
                    let (family, queue, queue_lock) = match dedicated {
                        Some((family, index)) => (
                            family,
                            device.raw_device().get_device_queue(family, index),
                            std::ptr::null(),
                        ),
                        None => (
                            device.queue_family_index(),
                            device.raw_queue(),
                            std::ptr::from_ref(shared_lock).cast(),
                        ),
                    };
                    let info = DesktopDeviceInfo {
                        instance: handle(instance.raw_instance().handle().as_raw()),
                        physical: handle(device.raw_physical_device().as_raw()),
                        device: handle(device.raw_device().handle().as_raw()),
                        queue: handle(queue.as_raw()),
                        family,
                        queue_lock,
                        acquire_queue,
                        release_queue,
                        instance_extension_count: iext.len() as u32,
                        instance_extensions: iext.as_ptr(),
                        device_extension_count: dext.len() as u32,
                        device_extensions: dext.as_ptr(),
                    };
                    Ok::<_, GpuError>((info, iext, dext, cache_key))
                })?
        };
        WINDOW.store(info.device as usize as u64, Ordering::Release);
        let device = ctx.device.clone();
        drop(ctx);
        *entry = Arc::downgrade(&owner);
        drop(entry);
        let pipeline_cache = cache_directory.and_then(|directory| {
            crate::pipeline_cache::desktop::Session::attach(&device, directory, &cache_key)
        });
        Ok(Self {
            _owner: owner,
            _pipeline_cache: pipeline_cache,
            _instance_extensions: iext,
            _device_extensions: dext,
            info,
        })
    }
}

#[allow(unsafe_code)]
extern "C" fn acquire_queue(lock: *const c_void) {
    unsafe { &*lock.cast::<wgpu::hal::vulkan::ExternalQueueLock>() }.lock_external();
}
#[allow(unsafe_code)]
extern "C" fn release_queue(lock: *const c_void) {
    unsafe { (&*lock.cast::<wgpu::hal::vulkan::ExternalQueueLock>()).unlock_external() };
}
