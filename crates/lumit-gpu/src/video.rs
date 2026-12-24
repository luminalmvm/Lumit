#![allow(unsafe_code)]

use crate::GpuContext;
use ash::vk::{self, Handle};
use lumit_budget::{Ledger, Reservation, Tier};
use std::sync::{
    mpsc::{sync_channel, Receiver, SyncSender},
    Arc,
};
use wgpu::hal::{self, api::Vulkan, Device as _};

#[repr(C)]
#[derive(Default)]
pub struct DeviceDesc {
    pub get_proc_addr: *const std::ffi::c_void,
    pub instance: u64,
    pub physical: u64,
    pub device: u64,
    pub features: *const std::ffi::c_void,
    pub instance_extensions: *const *const std::ffi::c_char,
    pub instance_count: i32,
    pub device_extensions: *const *const std::ffi::c_char,
    pub device_count: i32,
    pub graphics_family: u32,
    pub video_family: u32,
    pub video_caps: u32,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct PlaneSource {
    pub device: u64,
    pub physical: u64,
    pub image: u64,
    pub semaphore: u64,
    pub value: u64,
    pub layout: i32,
    pub width: u32,
    pub height: u32,
    pub bytes_per_sample: u32,
}

pub struct VideoDevice {
    device: wgpu::Device,
    ledger: Arc<Ledger>,
    instance_extensions: Vec<usize>,
    device_extensions: Vec<usize>,
    transfer: SyncSender<Job>,
    physical: u64,
    handle: u64,
}

impl GpuContext {
    pub fn video_device(&self) -> Option<Arc<VideoDevice>> {
        self.video.clone()
    }
}

pub(super) fn open(
    adapter: &wgpu::Adapter,
    desc: &wgpu::DeviceDescriptor<'_>,
) -> Option<(wgpu::Device, wgpu::Queue)> {
    if std::env::var_os("LUMIT_VULKAN_VIDEO").as_deref() != Some(std::ffi::OsStr::new("1")) {
        return None;
    }
    // SAFETY: The HAL opens this adapter with the same features, limits and memory hints as the wgpu descriptor.
    unsafe {
        let opened = adapter.as_hal::<Vulkan, _, _>(|a| {
            a?.open_with_video(desc.required_features, &desc.memory_hints)
        })?;
        adapter
            .create_device_from_hal::<Vulkan>(opened, desc, None)
            .ok()
    }
}

impl VideoDevice {
    pub const H264: u32 = vk::VideoCodecOperationFlagsKHR::DECODE_H264.as_raw();
    pub const HEVC: u32 = vk::VideoCodecOperationFlagsKHR::DECODE_H265.as_raw();
    pub const AV1: u32 = vk::VideoCodecOperationFlagsKHR::DECODE_AV1.as_raw();

    pub(super) fn start(device: &wgpu::Device, ledger: &Arc<Ledger>) -> Option<Arc<Self>> {
        let (transfer, jobs) = sync_channel(8);
        // SAFETY: The worker and context retain the device. Queue 2 is reserved for this single worker.
        let (video, worker) = unsafe {
            device.as_hal::<Vulkan, _, _>(|d| {
                let d = d?;
                let timeline = d.video_timeline()?;
                let raw = d.raw_device();
                let family = d.queue_family_index();
                let queue = raw.get_device_queue(family, 2);
                let extensions =
                    |list: &[&std::ffi::CStr]| list.iter().map(|s| s.as_ptr() as usize).collect();
                let video = Self {
                    device: device.clone(),
                    ledger: ledger.clone(),
                    transfer,
                    instance_extensions: extensions(d.shared_instance().extensions()),
                    device_extensions: extensions(d.enabled_device_extensions()),
                    physical: d.raw_physical_device().as_raw(),
                    handle: raw.handle().as_raw(),
                };
                let worker = Worker {
                    raw: raw.clone(),
                    device: device.clone(),
                    queue,
                    timeline,
                    family,
                };
                Some((video, worker))
            })
        }?;
        std::thread::Builder::new()
            .name("video-copy".to_owned())
            .spawn(move || worker.run(jobs))
            .ok()?;
        Some(Arc::new(video))
    }

    pub fn description(&self) -> DeviceDesc {
        // SAFETY: This handle is only built on a video-enabled Vulkan device. All pointers borrow self.
        unsafe {
            self.device.as_hal::<Vulkan, _, _>(|d| {
                let d = d?;
                let (family, features, codecs) = d.video_decode()?;
                let instance = d.shared_instance();
                Some(DeviceDesc {
                    get_proc_addr: instance.entry().static_fn().get_instance_proc_addr as *const _,
                    instance: instance.raw_instance().handle().as_raw(),
                    physical: self.physical,
                    device: self.handle,
                    features: std::ptr::from_ref(features).cast(),
                    instance_extensions: self.instance_extensions.as_ptr().cast(),
                    instance_count: self.instance_extensions.len() as i32,
                    device_extensions: self.device_extensions.as_ptr().cast(),
                    device_count: self.device_extensions.len() as i32,
                    graphics_family: d.queue_family_index(),
                    video_family: family,
                    video_caps: codecs.as_raw(),
                })
            })
        }
        .unwrap_or_default()
    }

    /// # Safety
    /// The caller must exclusively own the FFmpeg picture and timeline until return and keep their handles alive via keep.
    pub unsafe fn transfer(
        &self,
        source: &PlaneSource,
        keep: Box<dyn Send>,
    ) -> Option<Result<VideoFrame, TransferError>> {
        if source.device != self.handle
            || source.physical != self.physical
            || source.image == 0
            || source.semaphore == 0
            || source.value == u64::MAX
            || source.width == 0
            || source.height == 0
            || !source.width.is_multiple_of(2)
            || !source.height.is_multiple_of(2)
            || !matches!(source.bytes_per_sample, 1 | 2)
            || !matches!(
                vk::ImageLayout::from_raw(source.layout),
                vk::ImageLayout::VIDEO_DECODE_DPB_KHR
                    | vk::ImageLayout::VIDEO_DECODE_DST_KHR
                    | vk::ImageLayout::TRANSFER_SRC_OPTIMAL
            )
        {
            return None;
        }
        let row = source.width.checked_mul(source.bytes_per_sample)?;
        let pitch = row.checked_next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)?;
        let chroma = u64::from(pitch) * u64::from(source.height);
        let size = chroma.checked_add(chroma / 2)?;
        if size > self.device.limits().max_buffer_size {
            return None;
        }
        let charge = self.ledger.try_reserve(Tier::Vram, size)?;
        let (reply, result) = sync_channel(1);
        self.transfer
            .send(Job {
                source: *source,
                pitch,
                chroma,
                size,
                charge: Some(charge),
                reply,
                _keep: keep,
            })
            .ok()?;
        result.recv().ok()
    }
}

#[derive(Debug, thiserror::Error)]
#[error("video transfer did not retire")]
pub struct TransferError;

struct Job {
    source: PlaneSource,
    pitch: u32,
    chroma: u64,
    size: u64,
    charge: Option<Reservation>,
    reply: SyncSender<Result<VideoFrame, TransferError>>,
    _keep: Box<dyn Send>,
}

#[derive(Clone)]
pub struct VideoFrame(Arc<Picture>);

impl std::fmt::Debug for VideoFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VideoFrame")
            .field("bytes", &self.0.buffer.size())
            .finish()
    }
}

struct Picture {
    device: wgpu::Device,
    buffer: wgpu::Buffer,
    value: u64,
    width: u32,
    height: u32,
    pitch: u32,
    chroma: u64,
    wide: bool,
}

impl VideoFrame {
    #[must_use]
    pub fn bytes(&self) -> usize {
        usize::try_from(self.0.buffer.size()).unwrap_or(usize::MAX)
    }

    pub fn copy_planes(
        &self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        y: &wgpu::Texture,
        uv: &wgpu::Texture,
    ) -> bool {
        let p = &self.0;
        let formats = if p.wide {
            (wgpu::TextureFormat::R16Uint, wgpu::TextureFormat::Rg16Uint)
        } else {
            (wgpu::TextureFormat::R8Uint, wgpu::TextureFormat::Rg8Uint)
        };
        if p.device != ctx.device
            || (y.width(), y.height()) != (p.width, p.height)
            || (uv.width(), uv.height()) != (p.width / 2, p.height / 2)
            || (y.format(), uv.format()) != formats
        {
            return false;
        }
        // SAFETY: This value was signalled on the device timeline after both planes became readable.
        let waiting = unsafe {
            encoder.as_hal_mut::<Vulkan, _, _>(|e| e.is_some_and(|e| e.wait_for_video(p.value)))
        };
        if !waiting {
            return false;
        }
        for (dst, offset) in [(y, 0), (uv, p.chroma)] {
            encoder.copy_buffer_to_texture(
                wgpu::TexelCopyBufferInfo {
                    buffer: &p.buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset,
                        bytes_per_row: Some(p.pitch),
                        rows_per_image: None,
                    },
                },
                dst.as_image_copy(),
                wgpu::Extent3d {
                    width: dst.width(),
                    height: dst.height(),
                    depth_or_array_layers: 1,
                },
            );
        }
        true
    }
}

struct Worker {
    raw: ash::Device,
    device: wgpu::Device,
    queue: vk::Queue,
    timeline: vk::Semaphore,
    family: u32,
}

struct Pending {
    device: wgpu::Device,
    buffer: Option<hal::vulkan::Buffer>,
    job: Job,
}

impl Drop for Pending {
    fn drop(&mut self) {
        if let Some(buffer) = self.buffer.take() {
            // SAFETY: Only unwrapped buffers still owned by this device are released here.
            unsafe {
                self.device.as_hal::<Vulkan, _, _>(|d| {
                    if let Some(d) = d {
                        d.destroy_buffer(buffer)
                    }
                });
            }
        }
    }
}

impl Worker {
    fn run(&self, jobs: Receiver<Job>) {
        let info = vk::CommandPoolCreateInfo::default()
            .queue_family_index(self.family)
            .flags(vk::CommandPoolCreateFlags::TRANSIENT);
        // SAFETY: This thread owns the pool, waits for every batch and destroys it before the device.
        unsafe {
            let Ok(pool) = self.raw.create_command_pool(&info, None) else {
                return;
            };
            let allocation = vk::CommandBufferAllocateInfo::default()
                .command_pool(pool)
                .command_buffer_count(1);
            if let Ok(cmds) = self.raw.allocate_command_buffers(&allocation) {
                if let Some(&cmd) = cmds.first() {
                    for value in 1..u64::MAX {
                        let Ok(first) = jobs.recv() else { break };
                        let batch = std::iter::once(first)
                            .chain(jobs.try_iter().take(7))
                            .filter_map(|job| self.allocate(job))
                            .collect::<Vec<_>>();
                        if batch.is_empty() {
                            continue;
                        }
                        if self.submit(&batch, cmd, value).is_err() {
                            break;
                        }
                        let wait = vk::SemaphoreWaitInfo::default()
                            .semaphores(std::slice::from_ref(&self.timeline))
                            .values(std::slice::from_ref(&value));
                        if let Err(status) = self.raw.wait_semaphores(&wait, 2_000_000_000) {
                            drop(jobs);
                            for pending in &batch {
                                let _ = pending.job.reply.send(Err(TransferError));
                            }
                            if status != vk::Result::ERROR_DEVICE_LOST {
                                while !matches!(
                                    self.raw.wait_semaphores(&wait, 2_000_000_000),
                                    Ok(()) | Err(vk::Result::ERROR_DEVICE_LOST)
                                ) {
                                    std::thread::sleep(std::time::Duration::from_millis(100));
                                }
                            }
                            break;
                        }
                        for mut pending in batch {
                            let (Some(mut buffer), Some(charge)) =
                                (pending.buffer.take(), pending.job.charge.take())
                            else {
                                continue;
                            };
                            buffer.retain_until_destroyed(Box::new(move || drop(charge)));
                            let job = &pending.job;
                            let buffer = self.device.create_buffer_from_hal::<Vulkan>(
                                buffer,
                                &wgpu::BufferDescriptor {
                                    size: job.size,
                                    label: Some("video-planes"),
                                    usage: wgpu::BufferUsages::COPY_SRC
                                        | wgpu::BufferUsages::COPY_DST,
                                    mapped_at_creation: false,
                                },
                            );
                            let picture = Picture {
                                device: self.device.clone(),
                                buffer,
                                value,
                                width: job.source.width,
                                height: job.source.height,
                                pitch: job.pitch,
                                chroma: job.chroma,
                                wide: job.source.bytes_per_sample == 2,
                            };
                            let _ = job.reply.send(Ok(VideoFrame(Arc::new(picture))));
                        }
                        if self
                            .raw
                            .reset_command_pool(pool, vk::CommandPoolResetFlags::empty())
                            .is_err()
                        {
                            break;
                        }
                    }
                }
            }
            self.raw.destroy_command_pool(pool, None);
        }
    }

    unsafe fn allocate(&self, job: Job) -> Option<Pending> {
        let buffer = self.device.as_hal::<Vulkan, _, _>(|d| {
            d?.create_buffer(&hal::BufferDescriptor {
                label: Some("video-planes"),
                size: job.size,
                usage: hal::BufferUses::COPY_SRC | hal::BufferUses::COPY_DST,
                memory_flags: hal::MemoryFlags::empty(),
            })
            .ok()
        })?;
        Some(Pending {
            device: self.device.clone(),
            buffer: Some(buffer),
            job,
        })
    }

    unsafe fn submit(
        &self,
        batch: &[Pending],
        cmd: vk::CommandBuffer,
        value: u64,
    ) -> Result<(), vk::Result> {
        self.raw.begin_command_buffer(
            cmd,
            &vk::CommandBufferBeginInfo::default()
                .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
        )?;
        let mut waits = Vec::with_capacity(batch.len());
        let mut signals = Vec::with_capacity(batch.len() + 1);
        let semaphore = |sem, val| {
            vk::SemaphoreSubmitInfo::default()
                .semaphore(sem)
                .value(val)
                .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
        };
        for pending in batch {
            let job = &pending.job;
            let src = job.source;
            let sem = vk::Semaphore::from_raw(src.semaphore);
            if waits
                .iter()
                .any(|w: &vk::SemaphoreSubmitInfo<'_>| w.semaphore == sem)
            {
                return Err(vk::Result::ERROR_UNKNOWN);
            }
            waits.push(semaphore(sem, src.value));
            signals.push(semaphore(sem, src.value + 1));
            let dst = pending
                .buffer
                .as_ref()
                .ok_or(vk::Result::ERROR_UNKNOWN)?
                .raw_handle();
            if job.pitch != src.width * src.bytes_per_sample {
                self.raw.cmd_fill_buffer(cmd, dst, 0, job.size, 0);
                let barrier = vk::MemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::ALL_TRANSFER)
                    .dst_stage_mask(vk::PipelineStageFlags2::COPY)
                    .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                    .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE);
                self.raw.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().memory_barriers(std::slice::from_ref(&barrier)),
                );
            }
            let image = vk::Image::from_raw(src.image);
            let saved = vk::ImageLayout::from_raw(src.layout);
            let transfer = vk::ImageLayout::TRANSFER_SRC_OPTIMAL;
            let barrier = |old, new, access, after| {
                let b = vk::ImageMemoryBarrier2::default()
                    .image(image)
                    .old_layout(old)
                    .new_layout(new)
                    .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .src_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
                    .dst_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
                    .src_access_mask(access)
                    .dst_access_mask(after)
                    .subresource_range(
                        vk::ImageSubresourceRange::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .level_count(1)
                            .layer_count(1),
                    );
                self.raw.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().image_memory_barriers(std::slice::from_ref(&b)),
                );
            };
            let plane = |aspect, offset, d| {
                vk::BufferImageCopy::default()
                    .buffer_offset(offset)
                    .buffer_row_length(job.pitch / (d * src.bytes_per_sample))
                    .image_subresource(
                        vk::ImageSubresourceLayers::default()
                            .aspect_mask(aspect)
                            .layer_count(1),
                    )
                    .image_extent(vk::Extent3D {
                        width: src.width / d,
                        height: src.height / d,
                        depth: 1,
                    })
            };
            barrier(
                saved,
                transfer,
                vk::AccessFlags2::MEMORY_WRITE,
                vk::AccessFlags2::TRANSFER_READ,
            );
            self.raw.cmd_copy_image_to_buffer(
                cmd,
                image,
                transfer,
                dst,
                &[
                    plane(vk::ImageAspectFlags::PLANE_0, 0, 1),
                    plane(vk::ImageAspectFlags::PLANE_1, job.chroma, 2),
                ],
            );
            barrier(
                transfer,
                saved,
                vk::AccessFlags2::TRANSFER_READ,
                vk::AccessFlags2::MEMORY_READ | vk::AccessFlags2::MEMORY_WRITE,
            );
        }
        self.raw.end_command_buffer(cmd)?;
        signals.push(semaphore(self.timeline, value));
        let command = vk::CommandBufferSubmitInfo::default().command_buffer(cmd);
        let info = vk::SubmitInfo2::default()
            .wait_semaphore_infos(&waits)
            .signal_semaphore_infos(&signals)
            .command_buffer_infos(std::slice::from_ref(&command));
        self.raw
            .queue_submit2(self.queue, &[info], vk::Fence::null())
    }
}
