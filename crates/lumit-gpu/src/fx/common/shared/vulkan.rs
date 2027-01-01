use super::{GpuContext, SharedHandle};
use ash::vk;
#[cfg(target_os = "linux")]
use std::os::fd::FromRawFd;
#[cfg(windows)]
use std::os::windows::io::FromRawHandle;
use wgpu::hal::api::Vulkan;

#[cfg(windows)]
const KIND: vk::ExternalMemoryHandleTypeFlags = vk::ExternalMemoryHandleTypeFlags::OPAQUE_WIN32;
#[cfg(target_os = "linux")]
const KIND: vk::ExternalMemoryHandleTypeFlags = vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD;
#[cfg(windows)]
const EXTENSION: &std::ffi::CStr = ash::khr::external_memory_win32::NAME;
#[cfg(target_os = "linux")]
const EXTENSION: &std::ffi::CStr = ash::khr::external_memory_fd::NAME;

pub(super) const ALIGNMENT: u64 = 4096;

pub(super) struct Export {
    raw: ash::Device,
    family: u32,
    pub(super) uuid: [u8; 16],
    buffer: vk::Buffer,
    memory: vk::DeviceMemory,
    pub(super) allocation: u64,
    pub(super) handle: std::sync::Arc<SharedHandle>,
    _reservation: lumit_budget::Reservation,
}

fn allocate(ctx: &GpuContext, size: u64) -> Option<Export> {
    unsafe {
        ctx.device.as_hal::<Vulkan, _, _>(|hal| {
            let hal = hal?;
            if !hal.enabled_device_extensions().contains(&EXTENSION) {
                return None;
            }
            let raw = hal.raw_device();
            let instance = hal.shared_instance().raw_instance();
            let card = hal.raw_physical_device();
            let mut ids = vk::PhysicalDeviceIDProperties::default();
            let mut properties = vk::PhysicalDeviceProperties2::default().push_next(&mut ids);
            instance.get_physical_device_properties2(card, &mut properties);
            let kind = KIND;
            let usage = vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST;
            let info = vk::PhysicalDeviceExternalBufferInfo::default()
                .usage(usage)
                .handle_type(kind);
            let mut caps = vk::ExternalBufferProperties::default();
            instance.get_physical_device_external_buffer_properties(card, &info, &mut caps);
            if !caps
                .external_memory_properties
                .external_memory_features
                .contains(vk::ExternalMemoryFeatureFlags::EXPORTABLE)
            {
                return None;
            }
            let mut ext = vk::ExternalMemoryBufferCreateInfo::default().handle_types(kind);
            let create = vk::BufferCreateInfo::default()
                .size(size)
                .usage(usage)
                .sharing_mode(vk::SharingMode::EXCLUSIVE)
                .push_next(&mut ext);
            let buffer = raw.create_buffer(&create, None).ok()?;
            let req = raw.get_buffer_memory_requirements(buffer);
            let mut memory = vk::DeviceMemory::null();
            let result = (|| {
                let types = instance.get_physical_device_memory_properties(card);
                let index = (0..types.memory_type_count).find(|&i| {
                    req.memory_type_bits & (1 << i) != 0
                        && types.memory_types[i as usize]
                            .property_flags
                            .contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
                })?;
                let reservation = ctx.reserve_fresh(req.size).ok()?;
                let mut export = vk::ExportMemoryAllocateInfo::default().handle_types(kind);
                let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().buffer(buffer);
                let alloc = vk::MemoryAllocateInfo::default()
                    .allocation_size(req.size)
                    .memory_type_index(index)
                    .push_next(&mut export)
                    .push_next(&mut dedicated);
                memory = raw.allocate_memory(&alloc, None).ok()?;
                raw.bind_buffer_memory(buffer, memory, 0).ok()?;
                #[cfg(windows)]
                let handle = {
                    let win = ash::khr::external_memory_win32::Device::new(instance, raw);
                    let spec = vk::MemoryGetWin32HandleInfoKHR::default()
                        .memory(memory)
                        .handle_type(kind);
                    SharedHandle::from_raw_handle(win.get_memory_win32_handle(&spec).ok()? as _)
                };
                #[cfg(target_os = "linux")]
                let handle = {
                    let fd = ash::khr::external_memory_fd::Device::new(instance, raw);
                    let spec = vk::MemoryGetFdInfoKHR::default()
                        .memory(memory)
                        .handle_type(kind);
                    SharedHandle::from_raw_fd(fd.get_memory_fd(&spec).ok()?)
                };
                Some(Export {
                    raw: raw.clone(),
                    family: hal.queue_family_index(),
                    uuid: ids.device_uuid,
                    buffer,
                    memory,
                    allocation: req.size,
                    handle: std::sync::Arc::new(handle),
                    _reservation: reservation,
                })
            })();
            if result.is_none() {
                raw.destroy_buffer(buffer, None);
                if memory != vk::DeviceMemory::null() {
                    raw.free_memory(memory, None)
                }
            }
            result
        })
    }
}

impl Drop for Export {
    fn drop(&mut self) {
        unsafe { self.raw.free_memory(self.memory, None) }
    }
}

impl Export {
    pub(super) fn new(ctx: &GpuContext, size: u64) -> Option<(Self, wgpu::Buffer)> {
        const CUDA_PAGE: u64 = 2 * 1024 * 1024;
        let padded = size.checked_next_multiple_of(CUDA_PAGE)?;
        let export = if padded != size && padded <= ctx.device.limits().max_buffer_size {
            allocate(ctx, padded).or_else(|| allocate(ctx, size))
        } else {
            allocate(ctx, size)
        }?;
        let device = ctx.device.clone();
        let buffer = unsafe {
            let raw = wgpu::hal::vulkan::Device::buffer_from_raw(export.buffer);
            device.create_buffer_from_hal::<Vulkan>(raw, &super::descriptor(size))
        };
        Some((export, buffer))
    }

    pub(super) fn transfer(&self, encoder: &mut wgpu::CommandEncoder, release: bool) {
        let e = self;
        let access = vk::AccessFlags::MEMORY_WRITE | vk::AccessFlags::MEMORY_READ;
        let external = vk::QUEUE_FAMILY_EXTERNAL;
        let mut barrier = vk::BufferMemoryBarrier::default()
            .buffer(e.buffer)
            .offset(0)
            .size(vk::WHOLE_SIZE);
        barrier = if release {
            barrier
                .src_queue_family_index(e.family)
                .dst_queue_family_index(external)
                .src_access_mask(access)
        } else {
            barrier
                .src_queue_family_index(external)
                .dst_queue_family_index(e.family)
                .dst_access_mask(access)
        };
        unsafe {
            encoder.as_hal_mut::<Vulkan, _, _>(|hal| {
                if let Some(hal) = hal {
                    e.raw.cmd_pipeline_barrier(
                        hal.raw_handle(),
                        vk::PipelineStageFlags::ALL_COMMANDS,
                        vk::PipelineStageFlags::ALL_COMMANDS,
                        vk::DependencyFlags::empty(),
                        &[],
                        &[barrier],
                        &[],
                    );
                }
            });
        }
    }
}
