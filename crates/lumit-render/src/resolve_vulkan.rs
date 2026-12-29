#![allow(unsafe_code)]
use ash::vk;
use lumit_gpu::GpuContext;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

const HANDLE: vk::ExternalMemoryHandleTypeFlags = vk::ExternalMemoryHandleTypeFlags::OPAQUE_WIN32;

pub struct Picture {
    handle: OwnedHandle,
    size: u64,
    stride: u32,
    adapter: [u8; vk::UUID_SIZE],
    _allocation: Allocation,
    _device: wgpu::Device,
}

impl Picture {
    pub fn descriptor(&self) -> [u64; 5] {
        let uuid = u128::from_le_bytes(self.adapter);
        [
            self.handle.as_raw_handle() as usize as u64,
            self.size,
            u64::from(self.stride),
            uuid as u64,
            (uuid >> 64) as u64,
        ]
    }
}

struct Allocation {
    device: ash::Device,
    buffer: vk::Buffer,
    memory: vk::DeviceMemory,
}

impl Drop for Allocation {
    fn drop(&mut self) {
        unsafe {
            self.device.destroy_buffer(self.buffer, None);
            self.device.free_memory(self.memory, None);
        }
    }
}

pub(crate) fn publish(gpu: &GpuContext, texture: &wgpu::Texture) -> Result<Picture, String> {
    if lumit_gpu::unencoded(texture.format()) != wgpu::TextureFormat::Bgra8Unorm {
        return Err("Resolve delivery requires a BGRA display texture".into());
    }
    let extent = texture.size();
    let stride = (extent.width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let bytes = u64::from(stride) * u64::from(extent.height);
    unsafe {
        let (device, instance, physical, family) =
            gpu.device.as_hal::<wgpu::hal::api::Vulkan, _, _>(|hal| {
                let hal = hal.ok_or("Vulkan adapter unavailable")?;
                if !hal
                    .enabled_device_extensions()
                    .contains(&ash::khr::external_memory_win32::NAME)
                {
                    return Err("Vulkan adapter cannot export Windows GPU memory");
                }
                Ok((
                    hal.raw_device().clone(),
                    hal.shared_instance().raw_instance().clone(),
                    hal.raw_physical_device(),
                    hal.queue_family_index(),
                ))
            })?;
        let mut identity = vk::PhysicalDeviceIDProperties::default();
        let mut properties = vk::PhysicalDeviceProperties2::default().push_next(&mut identity);
        instance.get_physical_device_properties2(physical, &mut properties);
        let info = vk::PhysicalDeviceExternalBufferInfo::default()
            .usage(vk::BufferUsageFlags::TRANSFER_DST)
            .handle_type(HANDLE);
        let mut props = vk::ExternalBufferProperties::default();
        instance.get_physical_device_external_buffer_properties(physical, &info, &mut props);
        if !props
            .external_memory_properties
            .external_memory_features
            .contains(vk::ExternalMemoryFeatureFlags::EXPORTABLE)
        {
            return Err("This GPU cannot export a Vulkan transfer buffer".into());
        }
        let mut external = vk::ExternalMemoryBufferCreateInfo::default().handle_types(HANDLE);
        let desc = vk::BufferCreateInfo::default()
            .size(bytes)
            .usage(vk::BufferUsageFlags::TRANSFER_DST)
            .push_next(&mut external);
        let buffer = device
            .create_buffer(&desc, None)
            .map_err(|e| e.to_string())?;
        let mut allocation = Allocation {
            device: device.clone(),
            buffer,
            memory: vk::DeviceMemory::null(),
        };
        let req = device.get_buffer_memory_requirements(buffer);
        let memory = instance.get_physical_device_memory_properties(physical);
        let index = memory.memory_types[..memory.memory_type_count as usize]
            .iter()
            .enumerate()
            .find(|(i, m)| {
                req.memory_type_bits & (1 << i) != 0
                    && m.property_flags
                        .contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
            })
            .map(|(i, _)| i as u32)
            .ok_or("GPU export has no device-local memory")?;
        let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().buffer(buffer);
        let mut export = vk::ExportMemoryAllocateInfo::default().handle_types(HANDLE);
        let alloc = vk::MemoryAllocateInfo::default()
            .allocation_size(req.size)
            .memory_type_index(index)
            .push_next(&mut dedicated)
            .push_next(&mut export);
        allocation.memory = device
            .allocate_memory(&alloc, None)
            .map_err(|e| e.to_string())?;
        device
            .bind_buffer_memory(buffer, allocation.memory, 0)
            .map_err(|e| e.to_string())?;
        let ext = ash::khr::external_memory_win32::Device::new(&instance, &device);
        let handle = ext
            .get_memory_win32_handle(
                &vk::MemoryGetWin32HandleInfoKHR::default()
                    .memory(allocation.memory)
                    .handle_type(HANDLE),
            )
            .map_err(|e| e.to_string())?;
        let handle = OwnedHandle::from_raw_handle(handle as *mut _);
        let wrapper = wgpu::hal::vulkan::Device::buffer_from_raw(buffer);
        allocation.buffer = vk::Buffer::null();
        let output = gpu.device.create_buffer_from_hal::<wgpu::hal::api::Vulkan>(
            wrapper,
            &wgpu::BufferDescriptor {
                label: Some("Resolve GPU frame"),
                size: bytes,
                usage: wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            },
        );
        let mut cmd = gpu.device.create_command_encoder(&Default::default());
        cmd.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &output,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: None,
                },
            },
            extent,
        );
        let release = vk::BufferMemoryBarrier::default()
            .buffer(buffer)
            .size(vk::WHOLE_SIZE)
            .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
            .src_queue_family_index(family)
            .dst_queue_family_index(vk::QUEUE_FAMILY_EXTERNAL);
        cmd.as_hal_mut::<wgpu::hal::api::Vulkan, _, _>(|cmd| {
            let raw = cmd
                .ok_or("missing Vulkan delivery command buffer")?
                .raw_handle();
            device.cmd_pipeline_barrier(
                raw,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                vk::DependencyFlags::empty(),
                &[],
                &[release],
                &[],
            );
            Ok::<_, String>(())
        })?;
        let transfer = crate::profile::viewer::Transfer::start();
        let before = wgpu::core::FAILED_SUBMISSIONS.get();
        let submitted = gpu.queue.submit([cmd.finish()]);
        if wgpu::core::FAILED_SUBMISSIONS.get() != before {
            return Err("the card refused the Resolve image".into());
        }
        gpu.device
            .poll(wgpu::Maintain::WaitForSubmissionIndex(submitted));
        transfer.record("resolve_shared_buffer", bytes, 0);
        output.destroy();
        Ok(Picture {
            handle,
            size: req.size,
            stride,
            adapter: identity.device_uuid,
            _allocation: allocation,
            _device: gpu.device.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "requires a Vulkan GPU, matching CUDA/OpenCL drivers and the OFX test executable"]
    fn resolve_imports_vulkan_pixels_in_another_process() -> Result<(), Box<dyn std::error::Error>>
    {
        let gpu = lumit_gpu::GpuContext::headless()?;
        let size = wgpu::Extent3d {
            width: 65,
            height: 3,
            depth_or_array_layers: 1,
        };
        let image = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let pixels: Vec<_> = (0..3u8)
            .flat_map(|y| (0..65u8).flat_map(move |x| [x, y * 70, x + y, 255]))
            .collect();
        gpu.queue.write_texture(
            image.as_image_copy(),
            &pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size.width * 4),
                rows_per_image: None,
            },
            size,
        );
        let picture = super::publish(&gpu, &image)?;
        let status = std::process::Command::new(
            std::env::var_os("LUMIT_RESOLVE_INTEROP_TEST").ok_or("missing interop probe")?,
        )
        .arg(std::process::id().to_string())
        .args(picture.descriptor().map(|n| n.to_string()))
        .status()?;
        assert!(status.success());
        Ok(())
    }
}
