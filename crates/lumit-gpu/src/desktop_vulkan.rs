#![allow(unsafe_code)]
mod media_features;
use ash::vk;
use std::ffi::CStr;

#[repr(C)]
struct VideoFeature<const TYPE: i32> {
    s_type: vk::StructureType,
    p_next: *mut std::ffi::c_void,
    enabled: vk::Bool32,
}

impl<const TYPE: i32> VideoFeature<TYPE> {
    fn new() -> Self {
        Self {
            s_type: vk::StructureType::from_raw(TYPE),
            p_next: std::ptr::null_mut(),
            enabled: vk::FALSE,
        }
    }
}

type Vp9Features = VideoFeature<1_000_514_000>;
type VideoMaintenance2 = VideoFeature<1_000_586_000>;
unsafe impl vk::ExtendsPhysicalDeviceFeatures2 for Vp9Features {}
unsafe impl vk::ExtendsDeviceCreateInfo for Vp9Features {}
unsafe impl vk::ExtendsPhysicalDeviceFeatures2 for VideoMaintenance2 {}
unsafe impl vk::ExtendsDeviceCreateInfo for VideoMaintenance2 {}

const NVIDIA: u32 = 0x10de;

#[derive(Clone)]
pub struct VideoQueues {
    local_heap: Option<LocalHeap>,
    pub graphics_family: u32,
    pub decode_family: u32,
    pub decode_operations: u32,
    pub guard_av1: bool,
    pub encode_family: u32,
    pub encode_operations: u32,
    pub core_features: vk::PhysicalDeviceFeatures,
    pub media_features: media_features::MediaFeatures,
    pub presentation_queue: Option<u32>,
}

const AMD: u32 = 0x1002;

fn needs_video_workarounds(vendor: u32, driver: u32) -> bool {
    let version = (driver >> 22, (driver >> 14) & 0xff, (driver >> 6) & 0xff);
    let fixed = !cfg!(windows) && version >= (621, 73, 4);
    vendor == NVIDIA && !fixed
}

fn misorders_h264(vendor: u32, device: u32, driver: u32) -> bool {
    needs_video_workarounds(vendor, driver) && matches!(device >> 8, 0x2b | 0x2c | 0x2d | 0x2f)
}

fn vulkan_encoding(windows: bool, vendor: u32) -> bool {
    !(windows && vendor == AMD)
}

fn reads_right(
    card: &vk::PhysicalDeviceProperties,
    codec: vk::VideoCodecOperationFlagsKHR,
) -> bool {
    match codec {
        vk::VideoCodecOperationFlagsKHR::DECODE_H264 => {
            !misorders_h264(card.vendor_id, card.device_id, card.driver_version)
        }
        vk::VideoCodecOperationFlagsKHR::DECODE_AV1 => card.vendor_id == NVIDIA,
        _ => true,
    }
}

pub(crate) fn open(
    adapter: &wgpu::Adapter,
    descriptor: &wgpu::DeviceDescriptor<'_>,
) -> Result<((wgpu::Device, wgpu::Queue), VideoQueues), String> {
    #[cfg(windows)]
    if crate::device::plain() {
        return Err("safe graphics mode".into());
    }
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
                return Err("Vulkan media needs Vulkan 1.3".into());
            }
            if props.device_type == vk::PhysicalDeviceType::CPU {
                return Err("software Vulkan adapter".into());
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
            #[cfg(windows)]
            let external = ash::khr::external_memory_win32::NAME;
            #[cfg(target_os = "linux")]
            let external = ash::khr::external_memory_fd::NAME;
            if supports(external) && !extensions.contains(&external) {
                extensions.push(external);
            }
            let video_extensions = [vk::KHR_VIDEO_QUEUE_NAME, vk::KHR_VIDEO_DECODE_QUEUE_NAME];
            let has_video = video_extensions.iter().all(|name| supports(name));
            if has_video {
                for name in video_extensions {
                    if !extensions.contains(&name) {
                        extensions.push(name);
                    }
                }
            }
            let mut maintenance = vk::PhysicalDeviceVideoMaintenance1FeaturesKHR::default();
            if supports(vk::KHR_VIDEO_MAINTENANCE1_NAME) {
                let mut probe = vk::PhysicalDeviceFeatures2::default().push_next(&mut maintenance);
                instance.get_physical_device_features2(physical, &mut probe);
            }
            let mut encode_ops = vk::VideoCodecOperationFlagsKHR::empty();
            if vulkan_encoding(cfg!(windows), props.vendor_id)
                && maintenance.video_maintenance1 == vk::TRUE
                && supports(vk::KHR_VIDEO_QUEUE_NAME)
                && supports(vk::KHR_VIDEO_ENCODE_QUEUE_NAME)
            {
                for (name, op) in [
                    (
                        vk::KHR_VIDEO_ENCODE_H264_NAME,
                        vk::VideoCodecOperationFlagsKHR::ENCODE_H264,
                    ),
                    (
                        vk::KHR_VIDEO_ENCODE_H265_NAME,
                        vk::VideoCodecOperationFlagsKHR::ENCODE_H265,
                    ),
                ] {
                    if supports(name) {
                        encode_ops |= op;
                        for ext in [
                            vk::KHR_VIDEO_QUEUE_NAME,
                            vk::KHR_VIDEO_ENCODE_QUEUE_NAME,
                            name,
                        ] {
                            if !extensions.contains(&ext) {
                                extensions.push(ext);
                            }
                        }
                    }
                }
            }
            if !encode_ops.is_empty() && !extensions.contains(&vk::KHR_VIDEO_MAINTENANCE1_NAME) {
                extensions.push(vk::KHR_VIDEO_MAINTENANCE1_NAME);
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
            let guard_av1 = needs_video_workarounds(props.vendor_id, props.driver_version);
            let inline_name = c"VK_KHR_video_maintenance2";
            let mut inline = VideoMaintenance2::new();
            for (name, codec) in codecs {
                if !has_video || !supports(name) || !reads_right(&props, codec) {
                    continue;
                }
                if guard_av1 && codec == vk::VideoCodecOperationFlagsKHR::DECODE_AV1 {
                    if !supports(inline_name) {
                        continue;
                    }
                    let mut probe = vk::PhysicalDeviceFeatures2::default().push_next(&mut inline);
                    instance.get_physical_device_features2(physical, &mut probe);
                    if inline.enabled == vk::FALSE {
                        continue;
                    }
                    extensions.push(inline_name);
                }
                if !extensions.contains(&name) {
                    extensions.push(name);
                }
                operations |= codec;
            }
            let vp9_name = c"VK_KHR_video_decode_vp9";
            let mut vp9 = Vp9Features::new();
            if has_video && supports(vp9_name) {
                let mut probe = vk::PhysicalDeviceFeatures2::default().push_next(&mut vp9);
                instance.get_physical_device_features2(physical, &mut probe);
                if vp9.enabled != vk::FALSE {
                    extensions.push(vp9_name);
                    operations |= vk::VideoCodecOperationFlagsKHR::from_raw(0x8);
                }
            }
            let count = instance.get_physical_device_queue_family_properties2_len(physical);
            let mut video = vec![vk::QueueFamilyVideoPropertiesKHR::default(); count];
            let mut families: Vec<_> = video
                .iter_mut()
                .map(|q| {
                    let props = vk::QueueFamilyProperties2::default();
                    if has_video || !encode_ops.is_empty() {
                        props.push_next(q)
                    } else {
                        props
                    }
                })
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
                .unwrap_or(graphics);
            let encode = properties
                .iter()
                .enumerate()
                .filter(|(i, q)| {
                    q.queue_flags.contains(vk::QueueFlags::VIDEO_ENCODE_KHR)
                        && video[*i].video_codec_operations.intersects(encode_ops)
                })
                .max_by_key(|(i, _)| {
                    (video[*i].video_codec_operations & encode_ops)
                        .as_raw()
                        .count_ones()
                })
                .map(|(i, _)| i)
                .unwrap_or(graphics);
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
            if encode != graphics && encode != decode {
                queues.push(
                    vk::DeviceQueueCreateInfo::default()
                        .queue_family_index(encode as u32)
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
            let expect = supports(vk::KHR_SHADER_EXPECT_ASSUME_NAME);
            if expect && !extensions.contains(&vk::KHR_SHADER_EXPECT_ASSUME_NAME) {
                extensions.push(vk::KHR_SHADER_EXPECT_ASSUME_NAME);
            }
            let names: Vec<_> = extensions.iter().map(|e| e.as_ptr()).collect();
            let mut requested = adapter.physical_device_features(&extensions, features);
            let mut base = vk::DeviceCreateInfo::default()
                .queue_create_infos(&queues)
                .enabled_extension_names(&names);
            if !encode_ops.is_empty() {
                base = base.push_next(&mut maintenance);
            }
            if inline.enabled != vk::FALSE {
                base = base.push_next(&mut inline);
            }
            if vp9.enabled != vk::FALSE {
                base = base.push_next(&mut vp9);
            }
            let info = requested.add_to_device_create(base);
            let (raw, core_features, media_features) =
                media_features::create(instance, physical, info, expect)
                    .map_err(|e| e.to_string())?;
            let caps = VideoQueues {
                local_heap: (props.device_type == vk::PhysicalDeviceType::DISCRETE_GPU)
                    .then(|| {
                        LocalHeap::new(instance, physical, supports(vk::EXT_MEMORY_BUDGET_NAME))
                    })
                    .flatten(),
                graphics_family: graphics as u32,
                decode_family: decode as u32,
                decode_operations: (video[decode].video_codec_operations & operations).as_raw(),
                guard_av1: inline.enabled != vk::FALSE,
                encode_family: encode as u32,
                encode_operations: (video[encode].video_codec_operations & encode_ops).as_raw(),
                core_features,
                media_features,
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

pub(crate) fn reopen(
    adapter: &wgpu::Adapter,
    lost: &wgpu::Device,
) -> Option<(wgpu::Device, wgpu::Queue)> {
    const ANSWER_NS: u64 = 2_000_000_000;
    type Vulkan = wgpu::hal::api::Vulkan;
    let descriptor = wgpu::DeviceDescriptor {
        required_features: lost.features(),
        required_limits: lost.limits(),
        memory_hints: crate::device::memory_hints(adapter),
        ..Default::default()
    };
    let keep = lost.clone();
    // SAFETY: the new device keeps `lost`, which owns the Vulkan device, and
    // the two submit to its queue under one lock.
    unsafe {
        let open = adapter.as_hal::<Vulkan, _, _>(|adapter| {
            lost.as_hal::<Vulkan, _, _>(|device| {
                let (adapter, device) = (adapter?, device?);
                let raw = device.raw_device();
                let lock = std::sync::Arc::clone(device.share_queue_with_embedder());
                let fence = raw.create_fence(&vk::FenceCreateInfo::default(), None);
                let fence = fence.ok()?;
                lock.lock_external();
                let sent = raw.queue_submit(device.raw_queue(), &[], fence);
                lock.unlock_external();
                let answered = sent.and_then(|()| raw.wait_for_fences(&[fence], true, ANSWER_NS));
                if answered != Err(vk::Result::TIMEOUT) {
                    raw.destroy_fence(fence, None);
                }
                answered.ok()?;
                let open = adapter
                    .device_from_raw(
                        raw.clone(),
                        Some(Box::new(move || drop(keep))),
                        device.enabled_device_extensions(),
                        descriptor.required_features,
                        &descriptor.memory_hints,
                        device.queue_family_index(),
                        device.queue_index(),
                    )
                    .ok()?;
                open.device.share_queue_lock(lock);
                Some(open)
            })
        })?;
        adapter
            .create_device_from_hal::<Vulkan>(open, &descriptor, None)
            .ok()
    }
}

#[derive(Clone, Copy)]
struct LocalHeap {
    index: usize,
    capacity: u64,
    can_query: bool,
    #[cfg(windows)]
    adapter: Option<(u64, u32)>,
}

pub struct CardMemory {
    pub capacity: u64,
    pub free: u64,
    #[cfg(windows)]
    pub adapter: Option<(u64, u32)>,
}

impl LocalHeap {
    unsafe fn new(
        instance: &ash::Instance,
        physical: vk::PhysicalDevice,
        can_query: bool,
    ) -> Option<Self> {
        let memory = unsafe { instance.get_physical_device_memory_properties(physical) };
        let (index, heap) = memory
            .memory_heaps_as_slice()
            .iter()
            .enumerate()
            .filter(|(_, h)| h.flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL))
            .max_by_key(|(_, h)| h.size)?;
        #[cfg(windows)]
        let adapter = {
            let mut id = vk::PhysicalDeviceIDProperties::default();
            let mut props = vk::PhysicalDeviceProperties2::default().push_next(&mut id);
            unsafe { instance.get_physical_device_properties2(physical, &mut props) };
            (id.device_luid_valid == vk::TRUE && id.device_node_mask != 0).then(|| {
                (
                    u64::from_le_bytes(id.device_luid),
                    id.device_node_mask.trailing_zeros(),
                )
            })
        };
        Some(Self {
            index,
            capacity: heap.size,
            can_query,
            #[cfg(windows)]
            adapter,
        })
    }
}

impl crate::GpuContext {
    pub fn set_transient_reserve(&self, bytes: u64) {
        #[cfg(windows)]
        let bytes = if crate::device::plain() { 0 } else { bytes };
        // SAFETY: The allocator belongs to this device and only drains wholly unused blocks.
        unsafe {
            self.device
                .as_hal::<wgpu::hal::api::Vulkan, _, _>(|device| {
                    if let Some(device) = device {
                        device.set_transient_reserve(bytes);
                    }
                });
        }
    }

    pub(crate) fn release_empty_blocks(&self) {
        // SAFETY: The allocator belongs to this device and only drains wholly unused blocks.
        unsafe {
            self.device
                .as_hal::<wgpu::hal::api::Vulkan, _, _>(|device| {
                    if let Some(device) = device {
                        device.release_empty_blocks();
                    }
                });
        }
    }

    #[must_use]
    pub fn card_memory(&self) -> Option<CardMemory> {
        let heap = self.video_queues.as_ref()?.local_heap?;
        let mut free = heap.capacity;
        if heap.can_query {
            unsafe {
                self.device
                    .as_hal::<wgpu::hal::api::Vulkan, _, _>(|device| {
                        let device = device?;
                        let instance = device.shared_instance().raw_instance();
                        let mut budget = vk::PhysicalDeviceMemoryBudgetPropertiesEXT::default();
                        let mut props =
                            vk::PhysicalDeviceMemoryProperties2::default().push_next(&mut budget);
                        instance.get_physical_device_memory_properties2(
                            device.raw_physical_device(),
                            &mut props,
                        );
                        if budget.heap_budget[heap.index] != 0 {
                            free = budget.heap_budget[heap.index]
                                .saturating_sub(budget.heap_usage[heap.index]);
                        }
                        Some(())
                    })?;
            }
        }
        Some(CardMemory {
            capacity: heap.capacity,
            free,
            #[cfg(windows)]
            adapter: heap.adapter,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_affected_blackwell_drivers_misorder_h264_references() {
        let version = |major: u32, minor: u32, patch: u32| major << 22 | minor << 14 | patch << 6;
        let old = version(620, 70, 6);
        for id in [0x2b85, 0x2c02, 0x2d05, 0x2f04] {
            assert!(misorders_h264(NVIDIA, id, old));
            assert!(misorders_h264(NVIDIA, id, version(621, 73, 3)));
            assert_eq!(
                misorders_h264(NVIDIA, id, version(621, 73, 4)),
                cfg!(windows)
            );
            assert!(!misorders_h264(AMD, id, old));
        }
        assert!(!misorders_h264(NVIDIA, 0x2704, old));
        assert!(!misorders_h264(NVIDIA, 0x2208, old));
    }

    #[test]
    fn amd_on_windows_never_encodes_through_vulkan() {
        assert!(!vulkan_encoding(true, AMD));
        assert!(vulkan_encoding(false, AMD));
        for vendor in [0x10de, 0x8086] {
            assert!(vulkan_encoding(true, vendor));
            assert!(vulkan_encoding(false, vendor));
        }
    }

    #[test]
    fn a_card_at_rest_keeps_no_empty_blocks() {
        let Some(ctx) = crate::test_support::lease() else {
            return;
        };
        let live = || {
            // SAFETY: only the device's own counters are read.
            let counts = unsafe {
                ctx.device.as_hal::<wgpu::hal::api::Vulkan, _, _>(|device| {
                    device.map(|device| device.memory_object_activity())
                })
            };
            counts.map(|(made, freed)| made - freed)
        };
        ctx.rest();
        let Some(before) = live() else { return };
        let picture = crate::scratch::work_texture_desc(1024, 1024, crate::WORKING_FORMAT, "test");
        let pictures: Vec<_> = (0..16)
            .map(|_| ctx.device.create_texture(&picture))
            .collect();
        assert!(live() > Some(before));
        drop(pictures);
        ctx.settle();
        assert!(
            live() > Some(before),
            "an empty block is kept for the next picture"
        );
        ctx.rest();
        assert_eq!(live(), Some(before));
    }

    #[test]
    fn av1_goes_through_vulkan_only_where_it_was_seen_to_read_right() {
        let card = |vendor_id, device_id| vk::PhysicalDeviceProperties {
            vendor_id,
            device_id,
            driver_version: 620 << 22 | 70 << 14 | 6 << 6,
            ..Default::default()
        };
        let (blackwell, ada) = (card(NVIDIA, 0x2c02), card(NVIDIA, 0x2704));
        let (radeon, arc) = (card(AMD, 0x164e), card(0x8086, 0x56a0));
        let av1 = vk::VideoCodecOperationFlagsKHR::DECODE_AV1;
        assert!(reads_right(&blackwell, av1) && reads_right(&ada, av1));
        assert!(!reads_right(&radeon, av1) && !reads_right(&arc, av1));
        let h264 = vk::VideoCodecOperationFlagsKHR::DECODE_H264;
        assert!(!reads_right(&blackwell, h264));
        assert!(reads_right(&ada, h264) && reads_right(&radeon, h264));
        let hevc = vk::VideoCodecOperationFlagsKHR::DECODE_H265;
        assert!(reads_right(&blackwell, hevc) && reads_right(&radeon, hevc));
    }
}
