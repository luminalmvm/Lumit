use super::PhysicalDeviceFeatures;
use crate::vulkan::{Adapter, Api, Device};
use ash::{khr, vk, vk::VideoCodecOperationFlagsKHR as Codecs};
use std::sync::Arc;

pub(in crate::vulkan) struct VideoDecode {
    pub(in crate::vulkan) timeline: vk::Semaphore,
    family: u32,
    codecs: Codecs,
    enabled: vk::PhysicalDeviceFeatures2<'static>,
    hal: PhysicalDeviceFeatures,
    sync: vk::PhysicalDeviceSynchronization2Features<'static>,
    ycbcr: vk::PhysicalDeviceSamplerYcbcrConversionFeatures<'static>,
}

impl Adapter {
    unsafe fn decode_family(&self, supported: Codecs) -> Option<(u32, Codecs)> {
        let instance = &self.instance.raw;
        let count = unsafe { instance.get_physical_device_queue_family_properties2_len(self.raw) };
        let mut video = vec![vk::QueueFamilyVideoPropertiesKHR::default(); count];
        let mut families: Vec<_> = video
            .iter_mut()
            .map(|v| vk::QueueFamilyProperties2::default().push_next(v))
            .collect();
        unsafe { instance.get_physical_device_queue_family_properties2(self.raw, &mut families) };
        let queues: Vec<_> = families
            .into_iter()
            .map(|f| f.queue_family_properties)
            .collect();
        let graphics = queues.first()?;
        let required =
            vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE | vk::QueueFlags::TRANSFER;
        if graphics.queue_count < 3 || !graphics.queue_flags.contains(required) {
            return None;
        }
        queues
            .iter()
            .zip(video)
            .enumerate()
            .skip(1)
            .filter_map(|(i, (q, v))| {
                let codecs = v.video_codec_operations & supported;
                (q.queue_count > 0
                    && q.queue_flags.contains(vk::QueueFlags::VIDEO_DECODE_KHR)
                    && !codecs.is_empty())
                .then_some((i as u32, codecs))
            })
            .max_by_key(|(_, codecs)| {
                (
                    codecs.contains(Codecs::DECODE_H265),
                    codecs.as_raw().count_ones(),
                )
            })
    }

    pub unsafe fn open_with_video(
        &self,
        features: wgt::Features,
        memory_hints: &wgt::MemoryHints,
    ) -> Option<crate::OpenDevice<Api>> {
        let required = [khr::video_queue::NAME, khr::video_decode_queue::NAME];
        if self.instance.instance_api_version < vk::API_VERSION_1_3
            || self.phd_capabilities.device_api_version < vk::API_VERSION_1_3
            || !self.private_caps.timeline_semaphores
            || !required
                .iter()
                .all(|e| self.phd_capabilities.supports_extension(e))
        {
            return None;
        }
        let candidates = [
            (Codecs::DECODE_H265, khr::video_decode_h265::NAME),
            (Codecs::DECODE_H264, khr::video_decode_h264::NAME),
            (Codecs::DECODE_AV1, khr::video_decode_av1::NAME),
        ];
        let supported = candidates
            .iter()
            .filter(|(_, name)| self.phd_capabilities.supports_extension(name))
            .fold(Codecs::empty(), |available, (codec, _)| available | *codec);
        let (family, codecs) = unsafe { self.decode_family(supported)? };
        let mut sync = vk::PhysicalDeviceSynchronization2Features::default();
        let mut ycbcr = vk::PhysicalDeviceSamplerYcbcrConversionFeatures::default();
        let mut query = vk::PhysicalDeviceFeatures2::default()
            .push_next(&mut sync)
            .push_next(&mut ycbcr);
        unsafe {
            self.instance
                .raw
                .get_physical_device_features2(self.raw, &mut query)
        };
        if sync.synchronization2 == vk::FALSE || ycbcr.sampler_ycbcr_conversion == vk::FALSE {
            return None;
        }
        let mut extensions = self.required_device_extensions(features);
        extensions.extend(required);
        let base_count = extensions.len();
        for (codec, name) in candidates {
            if codecs.contains(codec) {
                extensions.push(name);
            }
        }
        let names: Vec<_> = extensions.iter().map(|e| e.as_ptr()).collect();
        let queues = [
            vk::DeviceQueueCreateInfo::default()
                .queue_family_index(0)
                .queue_priorities(&[1.0, 1.0, 1.0]),
            vk::DeviceQueueCreateInfo::default()
                .queue_family_index(family)
                .queue_priorities(&[1.0]),
        ];
        let hal = self.physical_device_features(&extensions, features);
        let mut video = Arc::new(VideoDecode {
            timeline: vk::Semaphore::null(),
            family,
            codecs,
            enabled: vk::PhysicalDeviceFeatures2::default().features(hal.core),
            hal,
            sync: vk::PhysicalDeviceSynchronization2Features::default().synchronization2(true),
            ycbcr: vk::PhysicalDeviceSamplerYcbcrConversionFeatures::default()
                .sampler_ycbcr_conversion(true),
        });
        let chain = Arc::get_mut(&mut video)?;
        let info = vk::DeviceCreateInfo::default()
            .queue_create_infos(&queues)
            .enabled_extension_names(&names)
            .push_next(&mut chain.sync)
            .push_next(&mut chain.ycbcr);
        let info = chain.hal.add_to_device_create(info);
        chain.enabled.p_next = info.p_next.cast_mut();
        let raw = match unsafe { self.instance.raw.create_device(self.raw, &info, None) } {
            Ok(raw) => raw,
            Err(_) if codecs.contains(Codecs::DECODE_H265) && codecs != Codecs::DECODE_H265 => {
                chain.codecs = Codecs::DECODE_H265;
                extensions.truncate(base_count + 1);
                let fallback = info.enabled_extension_names(names.get(..extensions.len())?);
                unsafe {
                    self.instance
                        .raw
                        .create_device(self.raw, &fallback, None)
                        .ok()?
                }
            }
            Err(_) => return None,
        };
        let opened = unsafe {
            self.device_from_raw(raw, None, &extensions, features, memory_hints, 0, 1)
                .ok()?
        };
        let shared = &opened.device.shared;
        let timeline = shared.new_timeline_semaphore().ok()?;
        chain.timeline = timeline;
        if shared.video.set(video).is_err() {
            unsafe { shared.raw.destroy_semaphore(timeline, None) };
            return None;
        }
        Some(opened)
    }
}

impl Device {
    pub fn video_decode(&self) -> Option<(u32, &vk::PhysicalDeviceFeatures2<'_>, Codecs)> {
        self.shared
            .video
            .get()
            .map(|v| (v.family, &v.enabled, v.codecs))
    }

    pub fn video_timeline(&self) -> Option<vk::Semaphore> {
        self.shared.video.get().map(|v| v.timeline)
    }
}
