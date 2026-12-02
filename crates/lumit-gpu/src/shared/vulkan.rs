//! A D3D11 texture imported into the renderer's Vulkan device. Flutter samples a
//! separate texture, so it never races Vulkan for ownership of this image.

use super::{GpuContext, LUID, SHARED_FORMAT};
use ash::{khr::external_memory_win32, vk};
use wgpu::hal::api::Vulkan;

const HANDLE_TYPE: vk::ExternalMemoryHandleTypeFlags =
    vk::ExternalMemoryHandleTypeFlags::D3D11_TEXTURE_KMT;

pub(super) fn adapter_luid(gpu: &GpuContext) -> Option<LUID> {
    unsafe {
        gpu.device.as_hal::<Vulkan, _, _>(|device| {
            let device = device?;
            let instance = device.shared_instance();
            if instance.instance_api_version() < vk::API_VERSION_1_1 {
                return None;
            }
            let mut ids = vk::PhysicalDeviceIDProperties::default();
            instance.raw_instance().get_physical_device_properties2(
                device.raw_physical_device(),
                &mut vk::PhysicalDeviceProperties2::default().push_next(&mut ids),
            );
            let luid = u64::from_le_bytes(ids.device_luid);
            (ids.device_luid_valid == vk::TRUE).then_some(LUID {
                LowPart: luid as u32,
                HighPart: (luid >> 32) as i32,
            })
        })
    }
}

pub(super) struct ImportedImage {
    device: ash::Device,
    image: vk::Image,
    memory: vk::DeviceMemory,
    family: u32,
    // wgpu 24 has no public explicit texture transition. A tracked one-pixel
    // copy puts the *whole display subresource* into COPY_SRC and retains it
    // through submission. Both transfers are recorded on wgpu's own encoder.
    tracker_target: wgpu::Texture,
    _device_owner: wgpu::Device,
}

impl ImportedImage {
    /// The caller retains the D3D11 texture behind this legacy handle until
    /// after the imported image is destroyed. KMT handles must never be closed.
    pub(super) unsafe fn new(
        gpu: &GpuContext,
        handle: isize,
        width: u32,
        height: u32,
    ) -> Result<Self, String> {
        let tracker_target = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Vulkan viewer copy source transition"),
            size: wgpu::Extent3d::default(),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: SHARED_FORMAT,
            usage: wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        gpu.device.as_hal::<Vulkan, _, _>(|hal| {
            let hal = hal.ok_or("Vulkan viewer requires a Vulkan device")?;
            if !hal
                .enabled_device_extensions()
                .contains(&external_memory_win32::NAME)
            {
                return Err("VK_KHR_external_memory_win32 is unavailable".into());
            }
            let instance = hal.shared_instance().raw_instance();
            let physical = hal.raw_physical_device();
            let device = hal.raw_device();
            let format = vk::Format::B8G8R8A8_UNORM;
            let usage = vk::ImageUsageFlags::TRANSFER_DST;
            let mut external =
                vk::PhysicalDeviceExternalImageFormatInfo::default().handle_type(HANDLE_TYPE);
            let info = vk::PhysicalDeviceImageFormatInfo2::default()
                .format(format)
                .ty(vk::ImageType::TYPE_2D)
                .tiling(vk::ImageTiling::OPTIMAL)
                .usage(usage)
                .push_next(&mut external);
            let mut properties = vk::ExternalImageFormatProperties::default();
            instance
                .get_physical_device_image_format_properties2(
                    physical,
                    &info,
                    &mut vk::ImageFormatProperties2::default().push_next(&mut properties),
                )
                .map_err(|e| format!("Vulkan D3D11 image format: {e}"))?;
            if !properties
                .external_memory_properties
                .external_memory_features
                .contains(vk::ExternalMemoryFeatureFlags::IMPORTABLE)
            {
                return Err("D3D11 shared BGRA images cannot be imported on this adapter".into());
            }
            let win32 = external_memory_win32::Device::new(instance, device);
            let mut handle_props = vk::MemoryWin32HandlePropertiesKHR::default();
            win32
                .get_memory_win32_handle_properties(HANDLE_TYPE, handle, &mut handle_props)
                .map_err(|e| format!("Vulkan D3D11 handle properties: {e}"))?;
            let mut external =
                vk::ExternalMemoryImageCreateInfo::default().handle_types(HANDLE_TYPE);
            let desc = vk::ImageCreateInfo::default()
                .push_next(&mut external)
                .image_type(vk::ImageType::TYPE_2D)
                .format(format)
                .extent(vk::Extent3D {
                    width,
                    height,
                    depth: 1,
                })
                .mip_levels(1)
                .array_layers(1)
                .samples(vk::SampleCountFlags::TYPE_1)
                .tiling(vk::ImageTiling::OPTIMAL)
                .usage(usage)
                .sharing_mode(vk::SharingMode::EXCLUSIVE);
            let image = device
                .create_image(&desc, None)
                .map_err(|e| format!("Vulkan viewer image: {e}"))?;
            // From here, Drop handles every partial construction failure.
            let mut imported = Self {
                device: device.clone(),
                image,
                memory: vk::DeviceMemory::null(),
                family: hal.queue_family_index(),
                tracker_target,
                _device_owner: gpu.device.clone(),
            };
            let requirements = device.get_image_memory_requirements(image);
            let types = requirements.memory_type_bits & handle_props.memory_type_bits;
            let props = instance.get_physical_device_memory_properties(physical);
            let index = (0..props.memory_type_count)
                .find(|&i| {
                    types & (1 << i) != 0
                        && props.memory_types[i as usize]
                            .property_flags
                            .contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
                })
                .ok_or("no compatible device-local memory for the D3D11 viewer image")?;
            let mut import = vk::ImportMemoryWin32HandleInfoKHR::default()
                .handle_type(HANDLE_TYPE)
                .handle(handle);
            let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(image);
            let allocation = vk::MemoryAllocateInfo::default()
                .allocation_size(requirements.size)
                .memory_type_index(index)
                .push_next(&mut import)
                .push_next(&mut dedicated);
            imported.memory = device
                .allocate_memory(&allocation, None)
                .map_err(|e| format!("Vulkan viewer memory import: {e}"))?;
            device
                .bind_image_memory(image, imported.memory, 0)
                .map_err(|e| format!("Vulkan viewer memory binding: {e}"))?;
            Ok(imported)
        })
    }

    pub(super) fn copy(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        display: &wgpu::Texture,
        size: wgpu::Extent3d,
    ) {
        encoder.copy_texture_to_texture(
            display.as_image_copy(),
            self.tracker_target.as_image_copy(),
            wgpu::Extent3d::default(),
        );
        // The standard copy above establishes the source layout. Only the
        // imported destination is transitioned below, outside wgpu's tracker.
        unsafe {
            let src = display.as_hal::<Vulkan, _, _>(|tex| tex.map(|t| t.raw_handle()));
            encoder.as_hal_mut::<Vulkan, _, _>(|hal| {
                let (Some(src), Some(hal)) = (src, hal) else {
                    return;
                };
                let cmd = hal.raw_handle();
                let layers = vk::ImageSubresourceLayers::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .layer_count(1);
                let range = vk::ImageSubresourceRange::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .level_count(1)
                    .layer_count(1);
                let barrier = vk::ImageMemoryBarrier::default()
                    .image(self.image)
                    .subresource_range(range);
                // Every presented frame overwrites the destination. Discard its
                // previous contents on acquire, including on the very first use.
                let acquire = barrier
                    .old_layout(vk::ImageLayout::UNDEFINED)
                    .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .src_queue_family_index(vk::QUEUE_FAMILY_EXTERNAL)
                    .dst_queue_family_index(self.family)
                    .dst_access_mask(vk::AccessFlags::TRANSFER_WRITE);
                self.device.cmd_pipeline_barrier(
                    cmd,
                    vk::PipelineStageFlags::TOP_OF_PIPE,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &[acquire],
                );
                let copy = vk::ImageCopy::default()
                    .src_subresource(layers)
                    .dst_subresource(layers)
                    .extent(vk::Extent3D {
                        width: size.width,
                        height: size.height,
                        depth: 1,
                    });
                self.device.cmd_copy_image(
                    cmd,
                    src,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    self.image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &[copy],
                );
                let release = barrier
                    .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .new_layout(vk::ImageLayout::GENERAL)
                    .src_queue_family_index(self.family)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_EXTERNAL)
                    .src_access_mask(vk::AccessFlags::TRANSFER_WRITE);
                self.device.cmd_pipeline_barrier(
                    cmd,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &[release],
                );
            });
        }
    }
}

impl Drop for ImportedImage {
    fn drop(&mut self) {
        // SharedTexture waits for completion before returning from each present.
        unsafe {
            self.device.destroy_image(self.image, None);
            self.device.free_memory(self.memory, None);
        }
    }
}
