use ash::vk::Handle;
use lumit_gpu::GpuContext;
use lumit_media::decode::vulkan::renderer_device;
use lumit_media::MediaError;

/// Borrow the already populated RGBA Vulkan image as a read-only source for
/// Lumit's colour and effects passes. The HAL waits on the video timeline at
/// first GPU use. It returns the image to FFmpeg only after its last GPU use.
pub fn sampled_texture(
    ctx: &GpuContext,
    rgba: lumit_media::decode::vulkan::AVFrame,
) -> Result<wgpu::Texture, MediaError> {
    let queues = ctx
        .video_queues
        .as_ref()
        .ok_or_else(|| MediaError::Ffmpeg("renderer has no media queue".into()))?;
    // SAFETY: the C acquire validates logical-device identity, exclusive
    // family ownership, RGBA format and read-only layout. This texture only
    // permits sampling. Its release guard owns the AVFrame and semaphore.
    #[allow(unsafe_code)]
    unsafe {
        let frame = ctx
            .device
            .as_hal::<wgpu::hal::api::Vulkan, _, _>(|device| {
                let device =
                    device.ok_or_else(|| MediaError::Ffmpeg("renderer device lost".into()))?;
                lumit_media::decode::vulkan::SampledImage::acquire(
                    rgba,
                    device.raw_device().handle().as_raw() as _,
                    queues.graphics_family,
                )
            })?;
        let size = wgpu::Extent3d {
            width: frame.width(),
            height: frame.height(),
            depth_or_array_layers: 1,
        };
        let ready = wgpu::hal::vulkan::ExternalProducer {
            layout: ash::vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            semaphore: ash::vk::Semaphore::from_raw(frame.timeline()),
            value: frame.ready(),
        };
        let image = ash::vk::Image::from_raw(frame.image());
        // The RGBA allocation allows a compatible sRGB sampled view. The
        // storage view used by the conversion shader remains ordinary UNORM.
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let hal_desc = wgpu::hal::TextureDescriptor {
            label: Some("decoded video"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::hal::TextureUses::RESOURCE,
            memory_flags: wgpu::hal::MemoryFlags::empty(),
            view_formats: vec![wgpu::TextureFormat::Rgba8Unorm],
        };
        let owner = std::sync::Mutex::new(frame);
        let mut texture = wgpu::hal::vulkan::Device::texture_from_raw(
            image,
            &hal_desc,
            Some(Box::new(move || drop(owner))),
        );
        texture.set_external_producer(ready);
        Ok(ctx
            .device
            .create_texture_from_hal::<wgpu::hal::api::Vulkan>(
                texture,
                &wgpu::TextureDescriptor {
                    label: hal_desc.label,
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[wgpu::TextureFormat::Rgba8Unorm],
                },
            ))
    }
}

/// Bind media to the exact logical device on which this project renders.
/// FFmpeg holds its own lifetime reference and uses its dedicated queues.
pub fn media_device(ctx: &GpuContext) -> Result<renderer_device::MediaDevice, MediaError> {
    let queues = ctx
        .video_queues
        .as_ref()
        .ok_or_else(|| MediaError::Ffmpeg("renderer has no Vulkan Video queues".into()))?;
    // SAFETY: desktop_vulkan::open reserved queue zero and enabled the named
    // synchronization features. The cloned wgpu device outlives all AVFrames.
    #[allow(unsafe_code)]
    unsafe {
        ctx.device.as_hal::<wgpu::hal::api::Vulkan, _, _>(|device| {
            let device = device.ok_or_else(|| MediaError::Ffmpeg("renderer device lost".into()))?;
            let instance = device.shared_instance();
            renderer_device::attach(
                renderer_device::Handles {
                    instance: instance.raw_instance().handle().as_raw() as _,
                    physical: device.raw_physical_device().as_raw() as _,
                    device: device.raw_device().handle().as_raw() as _,
                    core_features: std::ptr::from_ref(&queues.core_features).cast(),
                    version_features: [
                        std::ptr::from_ref(&queues.media_features.v11).cast(),
                        std::ptr::from_ref(&queues.media_features.v12).cast(),
                        std::ptr::from_ref(&queues.media_features.v13).cast(),
                    ],
                    expect_assume: queues.media_features.expect_assume,
                    instance_extensions: instance.extensions(),
                    device_extensions: device.enabled_device_extensions(),
                    graphics_family: queues.graphics_family,
                    decode_family: queues.decode_family,
                    decode_operations: queues.decode_operations,
                    encode_family: queues.encode_family,
                    encode_operations: queues.encode_operations,
                },
                ctx.device.clone(),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumit_media::decode::vulkan::{VulkanColour, VulkanVideoDecoder};
    use std::path::PathBuf;

    #[test]
    #[ignore = "requires a Vulkan decoder for LUMIT_VULKAN_TEST_MEDIA"]
    fn vulkan_readback_after_seeking() {
        compare_reader_to_reference(true);
    }

    #[test]
    #[ignore = "requires media the selected Vulkan adapter cannot decode"]
    fn unsupported_vulkan_profile_uses_software() {
        compare_reader_to_reference(false);
    }

    fn compare_reader_to_reference(expect_hardware: bool) {
        let ctx = GpuContext::headless().unwrap();
        lumit_media::decode::report_hardware_to(|line| eprintln!("{line}"));
        let _device = media_device(&ctx).unwrap();
        let path = PathBuf::from(std::env::var_os("LUMIT_VULKAN_TEST_MEDIA").unwrap());
        let index = lumit_media::index::load_or_build_index(&path, None).unwrap();
        let mut reference =
            lumit_media::decode::VideoDecoder::open_with(&path, index.clone(), false).unwrap();
        let mut reader =
            lumit_media::decode::VideoDecoder::open_with(&path, index.clone(), true).unwrap();
        for n in [0, index.frame_count() / 2, 0] {
            let actual = reader.frame_rgba(n, None).unwrap();
            assert_eq!(
                reader.is_hardware(),
                expect_hardware,
                "decoder for frame {n}"
            );
            let expected = reference.frame_rgba(n, None).unwrap();
            assert_eq!(actual.rgba.len(), expected.rgba.len());
            let worst = actual
                .rgba
                .iter()
                .zip(&expected.rgba)
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .unwrap();
            assert!(worst <= 1, "frame {n} differs by {worst}/255");
        }
    }

    #[test]
    #[ignore = "requires a Vulkan Video adapter and LUMIT_VULKAN_TEST_MEDIA"]
    fn decode_on_compositor_device() {
        let ctx = GpuContext::headless().unwrap();
        let device = media_device(&ctx).unwrap();
        let path = PathBuf::from(std::env::var_os("LUMIT_VULKAN_TEST_MEDIA").unwrap());
        let cache = std::env::var_os("LUMIT_VULKAN_TEST_INDEX").map(PathBuf::from);
        let index = lumit_media::index::load_or_build_index(&path, cache.as_deref()).unwrap();
        let frame = index.frame_count() / 2;
        let pts = index.pts_of_frame(frame).unwrap();
        let mut reference =
            lumit_media::decode::VideoDecoder::open_with(&path, index.clone(), false).unwrap();
        let mut reader =
            lumit_media::decode::VideoDecoder::open_with(&path, index.clone(), true).unwrap();
        let small = reader.frame_rgba(frame, Some(96)).unwrap();
        assert!(reader.is_hardware(), "CPU readers should decode on Vulkan");
        let cpu_small = reference.frame_rgba(frame, Some(96)).unwrap();
        let codec = lumit_media::probe::probe(&path)
            .unwrap()
            .video
            .unwrap()
            .codec;
        // FFmpeg's Vulkan ProRes IDCT and its software IDCT can differ by one
        // code value. Keep the existing bit-exact resized check for other codecs.
        let tolerance = u8::from(codec == "prores");
        assert_eq!(small.rgba.len(), cpu_small.rgba.len());
        assert!(small
            .rgba
            .iter()
            .zip(cpu_small.rgba)
            .all(|(a, b)| a.abs_diff(b) <= tolerance));
        let mut decoder = VulkanVideoDecoder::open(&path, index, &device.reference()).unwrap();
        let mut converter = VulkanColour::default();
        let rgba = converter.rgba(decoder.frame(frame).unwrap()).unwrap();
        assert_eq!(rgba.pts, pts);
        let texture = sampled_texture(&ctx, rgba).unwrap();
        drop((decoder, converter, device));
        let colour = lumit_gpu::ColourEngine::new(&ctx);
        let linear = colour.linearise(&ctx, &texture);
        let shown = colour.display(&ctx, &linear, lumit_gpu::DisplayParams::NEUTRAL);
        let actual = colour.readback8(&ctx, &shown).unwrap();
        let expected = reference.frame_rgba(frame, None).unwrap();
        assert_eq!(actual.len(), expected.rgba.len());
        let worst = actual
            .iter()
            .zip(&expected.rgba)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap();
        assert!(worst <= 1, "composited RGB differs by {worst}");
        eprintln!("frame {frame}, rendered through Vulkan, maximum channel difference {worst}/255");
    }
}
