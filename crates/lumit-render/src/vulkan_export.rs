//! Transfer the finished editor picture to an encoder-owned Vulkan image.
//! The queue waits for its last reader before overwriting a recycled image,
//! then signals the same image timeline for FFmpeg's colour conversion.
use ash::vk::{self, Handle};
use lumit_gpu::GpuContext;
use lumit_media::decode::vulkan::AVFrame;
use lumit_media::encode::vulkan::{self, ExportPool};

#[cfg(test)]
std::thread_local!(pub(crate) static COPIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) });

pub(super) fn publish(
    ctx: &GpuContext,
    source: &wgpu::Texture,
    pool: &ExportPool,
) -> Result<AVFrame, String> {
    let mut frame = pool.allocate().map_err(|e| e.to_string())?;
    let size = source.size();
    if (frame.width, frame.height) != (size.width as i32, size.height as i32) {
        return Err("Vulkan export dimensions differ from the rendered frame".into());
    }
    let queues = ctx
        .video_queues
        .as_ref()
        .ok_or("renderer has no Vulkan media device")?;
    // SAFETY: the AVFrame owns the allocation, which stays alive in both
    // consumers. The graphics submission is the only writer and the FFmpeg
    // graph gets the frame only after its new semaphore value is published.
    #[allow(unsafe_code)]
    unsafe {
        let (image, sem, value, layout) =
            ctx.device.as_hal::<wgpu::hal::api::Vulkan, _, _>(|d| {
                let device = d.ok_or("Vulkan export device lost")?;
                vulkan::destination(
                    &mut frame,
                    device.raw_device().handle().as_raw() as _,
                    queues.graphics_family,
                )
                .map_err(|e| e.to_string())
            })?;
        let semaphore = vk::Semaphore::from_raw(sem);
        let next = value
            .checked_add(1)
            .ok_or("Vulkan encoder timeline exhausted")?;
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let descriptor = wgpu::hal::TextureDescriptor {
            label: Some("encoder RGBA"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::hal::TextureUses::COPY_DST,
            memory_flags: wgpu::hal::MemoryFlags::empty(),
            view_formats: vec![],
        };
        let owner = std::sync::Mutex::new(frame.clone());
        let mut dest = wgpu::hal::vulkan::Device::texture_from_raw(
            vk::Image::from_raw(image),
            &descriptor,
            Some(Box::new(move || drop(owner))),
        );
        dest.set_external_producer(wgpu::hal::vulkan::ExternalProducer {
            layout: vk::ImageLayout::from_raw(layout),
            semaphore,
            value,
        });
        let dest = ctx
            .device
            .create_texture_from_hal::<wgpu::hal::api::Vulkan>(
                dest,
                &wgpu::TextureDescriptor {
                    label: descriptor.label,
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                },
            );
        let mut commands = ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("copy composite into encoder"),
            });
        commands.copy_texture_to_texture(source.as_image_copy(), dest.as_image_copy(), size);
        commands
            .as_hal_mut::<wgpu::hal::api::Vulkan, _, _>(|c| {
                c.map(|c| c.signal_external(semaphore, next))
            })
            .ok_or("Vulkan export queue lost")?;
        ctx.queue.submit([commands.finish()]);
        vulkan::written(&mut frame, next);
    }
    #[cfg(test)]
    COPIES.with(|n| n.set(n.get() + 1));
    Ok(frame)
}
