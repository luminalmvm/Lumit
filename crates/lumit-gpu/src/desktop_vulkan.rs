//! A single logical device for Vulkan Video, rendering and presentation. FFmpeg
//! gets queue zero in its families, wgpu gets queue one on the graphics family.
//! Independent queue handles avoid a host-side mutex between decode and render.
#![allow(unsafe_code)]
use ash::vk;
use std::ffi::CStr;

#[derive(Clone)]
pub struct VideoQueues {
    pub graphics_family: u32,
    pub decode_family: u32,
    pub decode_operations: u32,
    pub core_features: vk::PhysicalDeviceFeatures,
    /// Queue two is available to a native window when the family exposes it.
    pub presentation_queue: Option<u32>,
}

pub(crate) fn open(
    adapter: &wgpu::Adapter,
    descriptor: &wgpu::DeviceDescriptor<'_>,
) -> Result<((wgpu::Device, wgpu::Queue), VideoQueues), String> {
    let features = descriptor.required_features;
    // SAFETY: the raw device uses this adapter, its wgpu features and
    // extensions, and the indicated graphics queue. Ownership passes to HAL.
    let (open, queues) = unsafe {
        adapter.as_hal::<wgpu::hal::api::Vulkan, _, _>(|adapter| {
            let adapter = adapter.ok_or("Vulkan adapter unavailable")?;
            let instance = adapter.shared_instance().raw_instance();
            let physical = adapter.raw_physical_device();
            let props = instance.get_physical_device_properties(physical);
            if props.api_version < vk::API_VERSION_1_3 {
                return Err("Vulkan Video needs Vulkan 1.3".into());
            }
            let available = instance
                .enumerate_device_extension_properties(physical)
                .map_err(|e| e.to_string())?;
            let supports = |name: &CStr| {
                available
                    .iter()
                    .any(|e| e.extension_name_as_c_str().ok() == Some(name))
            };
            let mut extensions = adapter.required_device_extensions(features);
            for name in [vk::KHR_VIDEO_QUEUE_NAME, vk::KHR_VIDEO_DECODE_QUEUE_NAME] {
                if !supports(name) {
                    return Err(format!("missing {}", name.to_string_lossy()));
                }
                if !extensions.contains(&name) {
                    extensions.push(name);
                }
            }
            let codecs = [
                (
                    vk::KHR_VIDEO_DECODE_H264_NAME,
                    vk::VideoCodecOperationFlagsKHR::DECODE_H264,
                ),
                (
                    vk::KHR_VIDEO_DECODE_H265_NAME,
                    vk::VideoCodecOperationFlagsKHR::DECODE_H265,
                ),
                (
                    vk::KHR_VIDEO_DECODE_AV1_NAME,
                    vk::VideoCodecOperationFlagsKHR::DECODE_AV1,
                ),
            ];
            let mut operations = vk::VideoCodecOperationFlagsKHR::empty();
            for (name, codec) in codecs {
                if supports(name) {
                    if !extensions.contains(&name) {
                        extensions.push(name);
                    }
                    operations |= codec;
                }
            }
            let count = instance.get_physical_device_queue_family_properties2_len(physical);
            let mut video = vec![vk::QueueFamilyVideoPropertiesKHR::default(); count];
            let mut families: Vec<_> = video
                .iter_mut()
                .map(|q| vk::QueueFamilyProperties2::default().push_next(q))
                .collect();
            instance.get_physical_device_queue_family_properties2(physical, &mut families);
            let properties: Vec<_> = families.iter().map(|q| q.queue_family_properties).collect();
            drop(families);
            let graphics = properties
                .iter()
                .position(|q| {
                    q.queue_count >= 2
                        && q.queue_flags
                            .contains(vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE)
                })
                .ok_or("no independent graphics queue for decoding")?;
            let decode = properties
                .iter()
                .enumerate()
                .filter(|(i, q)| {
                    q.queue_flags.contains(vk::QueueFlags::VIDEO_DECODE_KHR)
                        && video[*i].video_codec_operations.intersects(operations)
                })
                .max_by_key(|(i, _)| {
                    (video[*i].video_codec_operations & operations)
                        .as_raw()
                        .count_ones()
                })
                .map(|(i, _)| i)
                .ok_or("no supported video decode queue")?;
            let graphics_count = properties[graphics].queue_count.min(3) as usize;
            let priorities = [1.0; 3];
            let mut queues = vec![vk::DeviceQueueCreateInfo::default()
                .queue_family_index(graphics as u32)
                .queue_priorities(&priorities[..graphics_count])];
            if graphics != decode {
                queues.push(
                    vk::DeviceQueueCreateInfo::default()
                        .queue_family_index(decode as u32)
                        .queue_priorities(&priorities[..1]),
                );
            }
            let mut sync = vk::PhysicalDeviceSynchronization2Features::default();
            let mut ycbcr = vk::PhysicalDeviceSamplerYcbcrConversionFeatures::default();
            let mut timeline = vk::PhysicalDeviceTimelineSemaphoreFeatures::default();
            let mut support = vk::PhysicalDeviceFeatures2::default()
                .push_next(&mut sync)
                .push_next(&mut ycbcr)
                .push_next(&mut timeline);
            instance.get_physical_device_features2(physical, &mut support);
            if sync.synchronization2 == 0
                || ycbcr.sampler_ycbcr_conversion == 0
                || timeline.timeline_semaphore == 0
            {
                return Err("required Vulkan synchronization or plane sampling unavailable".into());
            }
            let names: Vec<_> = extensions.iter().map(|e| e.as_ptr()).collect();
            let mut requested = adapter.physical_device_features(&extensions, features);
            let base = vk::DeviceCreateInfo::default()
                .queue_create_infos(&queues)
                .enabled_extension_names(&names);
            let mut sync =
                vk::PhysicalDeviceSynchronization2Features::default().synchronization2(true);
            let info = requested.add_to_device_create(base.push_next(&mut sync));
            // wgpu 24 already places these two structs in its pNext chain on
            // Vulkan 1.3. Enabling extra supported features in those structs
            // avoids duplicate feature declarations at vkCreateDevice.
            let mut next = info.p_next.cast_mut().cast::<vk::BaseOutStructure>();
            while !next.is_null() {
                let following = (*next).p_next;
                match (*next).s_type {
                    vk::StructureType::PHYSICAL_DEVICE_SAMPLER_YCBCR_CONVERSION_FEATURES => {
                        (*next.cast::<vk::PhysicalDeviceSamplerYcbcrConversionFeatures>())
                            .sampler_ycbcr_conversion = vk::TRUE
                    }
                    vk::StructureType::PHYSICAL_DEVICE_TIMELINE_SEMAPHORE_FEATURES => {
                        (*next.cast::<vk::PhysicalDeviceTimelineSemaphoreFeatures>())
                            .timeline_semaphore = vk::TRUE
                    }
                    _ => {}
                }
                next = following;
            }
            let raw = instance
                .create_device(physical, &info, None)
                .map_err(|e| e.to_string())?;
            let caps = VideoQueues {
                graphics_family: graphics as u32,
                decode_family: decode as u32,
                decode_operations: (video[decode].video_codec_operations & operations).as_raw(),
                core_features: *info.p_enabled_features,
                presentation_queue: (graphics_count >= 3).then_some(2),
            };
            let cleanup = raw.clone();
            let open = adapter
                .device_from_raw(
                    raw,
                    None,
                    &extensions,
                    features,
                    &descriptor.memory_hints,
                    graphics as u32,
                    1,
                )
                .map_err(|e| {
                    cleanup.destroy_device(None);
                    format!("wrap Vulkan device: {e:?}")
                })?;
            Ok::<_, String>((open, caps))
        })
    }?;
    let pair =
        unsafe { adapter.create_device_from_hal::<wgpu::hal::api::Vulkan>(open, descriptor, None) }
            .map_err(|e| e.to_string())?;
    Ok((pair, queues))
}
