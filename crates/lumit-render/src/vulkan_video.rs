use ash::vk::Handle;
use lumit_gpu::GpuContext;
use lumit_media::decode::vulkan::renderer_device;
use lumit_media::MediaError;

pub fn sampled_texture(
    ctx: &GpuContext,
    rgba: lumit_media::decode::vulkan::colour::RgbaPicture,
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
                lumit_media::decode::vulkan::colour::SampledImage::acquire(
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
        let (format, views): (_, &[wgpu::TextureFormat]) = if frame.deep() {
            (wgpu::TextureFormat::Rgba16Float, &[])
        } else {
            (
                wgpu::TextureFormat::Rgba8UnormSrgb,
                &[wgpu::TextureFormat::Rgba8Unorm],
            )
        };
        let hal_desc = wgpu::hal::TextureDescriptor {
            label: Some("decoded video"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::hal::TextureUses::RESOURCE,
            memory_flags: wgpu::hal::MemoryFlags::empty(),
            view_formats: views.to_vec(),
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
                    view_formats: views,
                },
            ))
    }
}

fn loader(instance: &wgpu::hal::vulkan::InstanceShared) -> *const std::ffi::c_void {
    static NEVER_CLOSED: std::sync::OnceLock<ash::Entry> = std::sync::OnceLock::new();
    let entry = NEVER_CLOSED.get_or_init(|| instance.entry().clone());
    entry.static_fn().get_instance_proc_addr as *const _
}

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
                    loader: loader(instance),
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
                    guard_av1: queues.guard_av1,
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
    mod every_clip;

    use super::*;
    use lumit_media::decode::vulkan::{colour::VulkanColour, VulkanVideoDecoder};
    use std::path::PathBuf;

    #[test]
    #[ignore = "requires a Vulkan decoder for LUMIT_VULKAN_TEST_MEDIA"]
    fn vulkan_readback_after_seeking() -> Result<(), Box<dyn std::error::Error>> {
        compare_reader_to_reference(true)?;
        Ok(())
    }

    #[test]
    #[ignore = "requires media the selected Vulkan adapter cannot decode"]
    fn unsupported_vulkan_profile_uses_software() -> Result<(), Box<dyn std::error::Error>> {
        compare_reader_to_reference(false)?;
        Ok(())
    }

    fn compare_reader_to_reference(
        expect_hardware: bool,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let ctx = GpuContext::headless()?;
        lumit_media::decode::report_hardware_to(|line| eprintln!("{line}"));
        let _device = media_device(&ctx)?;
        let path =
            PathBuf::from(std::env::var_os("LUMIT_VULKAN_TEST_MEDIA").ok_or("missing test media")?);
        let index = lumit_media::index::load_or_build_index(&path, None)?;
        let mut reference =
            lumit_media::decode::VideoDecoder::open_with(&path, index.clone(), false)?;
        let mut reader = lumit_media::decode::VideoDecoder::open_with(&path, index.clone(), true)?;
        for n in [0, index.frame_count() / 2, 0] {
            let actual = reader.frame_rgba(n, None)?;
            assert_eq!(
                reader.is_hardware(),
                expect_hardware,
                "decoder for frame {n}"
            );
            let expected = reference.frame_rgba(n, None)?;
            assert_eq!(actual.rgba.len(), expected.rgba.len());
            let worst = actual
                .rgba
                .iter()
                .zip(&expected.rgba)
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .ok_or("empty video")?;
            assert!(worst <= 1, "frame {n} differs by {worst}/255");
        }
        Ok(())
    }

    #[test]
    fn av1_tiled_frames_with_and_without_reference_motion() -> Result<(), Box<dyn std::error::Error>>
    {
        let encode = "-frames:v 12 -c:v libaom-av1 -cpu-used 8 -threads 4 -tiles 2x4 -aom-params enable-ref-frame-mvs=1";
        for resilience in ["default", "0"] {
            agrees_with_the_processor(
                "tiled.mkv",
                "testsrc2=s=512x512:r=30",
                encode.split(' ').chain(["-error-resilience", resilience]),
            )?;
        }
        Ok(())
    }

    #[test]
    fn h264_stays_right_past_the_wrap_of_its_frame_numbers(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let x264 = "keyint=250:scenecut=0:ref=3:weightp=0";
        let encode = "-frames:v 40 -c:v libx264 -bf 0 -pix_fmt yuv420p -x264-params";
        agrees_with_the_processor(
            "wraps.mp4",
            "testsrc2=s=256x144:r=30",
            encode.split(' ').chain([x264]),
        )
    }

    #[test]
    fn h264_in_slices_keeps_every_slice() -> Result<(), Box<dyn std::error::Error>> {
        let x264 = "slices=8:keyint=20:bframes=4:b-pyramid=normal";
        let encode = "-frames:v 24 -c:v libx264 -pix_fmt yuv420p -x264-params";
        agrees_with_the_processor(
            "slices.mp4",
            "mandelbrot=s=640x360:r=30",
            encode.split(' ').chain([x264]),
        )
    }

    #[test]
    fn h264_jumps_right_to_an_open_keyframe() -> Result<(), Box<dyn std::error::Error>> {
        let x264 = "tff=1:bframes=3:ref=6:keyint=25:open-gop=1";
        let encode = "-frames:v 150 -c:v libx264 -pix_fmt yuv420p -x264-params";
        agrees_with_the_processor(
            "open.mp4",
            "testsrc2=s=640x368:r=30",
            encode.split(' ').chain([x264]),
        )
    }

    #[test]
    fn a_tiny_clip_reads_as_it_does_on_the_processor() -> Result<(), Box<dyn std::error::Error>> {
        for (size, encoder) in [
            ("320x240", "libx264"),
            ("48x48", "libx264"),
            ("32x128", "libx264"),
            ("64x16", "libx265"),
        ] {
            agrees_with_the_processor(
                "tiny.mp4",
                &format!("testsrc2=s={size}:r=30"),
                format!("-frames:v 12 -c:v {encoder} -pix_fmt yuv420p").split(' '),
            )?;
        }
        Ok(())
    }

    #[test]
    fn interlaced_h264_past_hd_reads_as_it_does_on_the_processor(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let encode = "-frames:v 6 -c:v libx264 -preset veryfast -pix_fmt yuv420p -flags +ildct+ilme -x264-params tff=1";
        agrees_with_the_processor("fields.mkv", "testsrc2=s=2560x1440:r=24", encode.split(' '))
    }

    #[test]
    fn prores_plays_where_the_card_refuses_its_shaders() -> Result<(), Box<dyn std::error::Error>> {
        let clear = "4 -vf format=rgba,colorchannelmixer=ar=0.5:aa=0 -pix_fmt yuva444p10le";
        for format in ["2 -pix_fmt yuv422p10le", clear] {
            let encode = format!("-frames:v 8 -c:v prores_ks -profile:v {format}");
            agrees_with_the_processor("shaders.mov", "testsrc2=s=256x144:r=30", encode.split(' '))?;
        }
        Ok(())
    }

    #[test]
    fn a_clip_keeps_the_decoding_device_it_opened_on() -> Result<(), Box<dyn std::error::Error>> {
        let Ok(ctx) = GpuContext::headless() else {
            lumit_gpu::no_adapter();
            return Ok(());
        };
        let Ok(device) = media_device(&ctx) else {
            return Ok(());
        };
        let dir = tempfile::tempdir()?;
        let encode = "-frames:v 4 -c:v libx265 -pix_fmt yuv420p".split(' ');
        let Some(path) = made(dir.path(), "kept.mp4", "testsrc2=s=256x144:r=30", encode)? else {
            return Ok(());
        };
        let index = lumit_media::index::load_or_build_index(&path, None)?;
        let Ok(reader) = VulkanVideoDecoder::open(&path, index, &device) else {
            return Ok(());
        };
        let opened_on = device.reference().data;
        drop(device);
        assert_eq!(media_device(&ctx)?.reference().data, opened_on);
        drop(reader);
        Ok(())
    }

    fn made<'a>(
        dir: &std::path::Path,
        name: &str,
        source: &str,
        encode: impl Iterator<Item = &'a str>,
    ) -> Result<Option<PathBuf>, Box<dyn std::error::Error>> {
        let Some(ffmpeg) = lumit_media::index::tests_support::ffmpeg_bin() else {
            eprintln!("skipping: no ffmpeg CLI");
            return Ok(None);
        };
        let path = dir.join(name);
        let made = std::process::Command::new(ffmpeg)
            .args(["-v", "error", "-f", "lavfi", "-i", source])
            .args(encode)
            .arg(&path)
            .status()?;
        assert!(made.success());
        Ok(Some(path))
    }

    fn agrees_with_the_processor<'a>(
        name: &str,
        source: &str,
        encode: impl Iterator<Item = &'a str> + Clone,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let Ok(ctx) = GpuContext::headless() else {
            lumit_gpu::no_adapter();
            return Ok(());
        };
        let Ok(device) = media_device(&ctx) else {
            return Ok(());
        };
        let dir = tempfile::tempdir()?;
        let clear = encode.clone().any(|word| word == "yuva444p10le");
        let Some(path) = made(dir.path(), name, source, encode)? else {
            return Ok(());
        };
        let index = lumit_media::index::load_or_build_index(&path, None)?;
        let open = |card| lumit_media::decode::VideoDecoder::open_with(&path, index.clone(), card);
        let (mut reference, mut reader) = (open(false)?, open(true)?);
        let mut resident = VulkanVideoDecoder::open(&path, index.clone(), &device).ok();
        let mut converter = VulkanColour::default();
        let colour = lumit_gpu::ColourEngine::new(&ctx);
        let count = index.frame_count();
        let jumps = (0..30).map(|i| (i * 7919 + 3 * i * i) % count);
        for n in (0..count).chain(jumps) {
            let expected = reference.frame_rgba(n, None)?.narrowed();
            let solid = expected.rgba.chunks_exact(4).all(|p| p[3] == 255);
            assert_eq!(solid, !clear, "frame {n} transparency");
            let near = |actual: &[u8]| {
                actual.len() == expected.rgba.len()
                    && (actual.iter().zip(&expected.rgba)).all(|(a, b)| a.abs_diff(*b) <= 1)
            };
            assert!(
                near(&reader.frame_rgba(n, None)?.narrowed().rgba),
                "frame {n} read back"
            );
            let Some(frame) = resident.as_mut().and_then(|video| video.frame(n).ok()) else {
                resident = None;
                continue;
            };
            let texture = sampled_texture(&ctx, converter.rgba(frame)?)?;
            let linear = colour.linearise_video(&ctx, &texture, None);
            let shown = colour.display(&ctx, &linear, lumit_gpu::DisplayParams::NEUTRAL);
            assert!(
                near(&colour.readback8(&ctx, &shown)?),
                "frame {n} on the card"
            );
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires a Vulkan Video adapter and LUMIT_VULKAN_TEST_MEDIA"]
    fn decode_on_compositor_device() -> Result<(), Box<dyn std::error::Error>> {
        let ctx = GpuContext::headless()?;
        let device = media_device(&ctx)?;
        let path =
            PathBuf::from(std::env::var_os("LUMIT_VULKAN_TEST_MEDIA").ok_or("missing test media")?);
        let cache = std::env::var_os("LUMIT_VULKAN_TEST_INDEX").map(PathBuf::from);
        let index = lumit_media::index::load_or_build_index(&path, cache.as_deref())?;
        let frame = index.frame_count() / 2;
        let pts = index.pts_of_frame(frame).ok_or("missing frame timestamp")?;
        let mut reference =
            lumit_media::decode::VideoDecoder::open_with(&path, index.clone(), false)?;
        let mut reader = lumit_media::decode::VideoDecoder::open_with(&path, index.clone(), true)?;
        let small = reader.frame_rgba(frame, Some(96))?;
        assert!(reader.is_hardware(), "CPU readers should decode on Vulkan");
        let cpu_small = reference.frame_rgba(frame, Some(96))?;
        assert!(small.rgba == cpu_small.rgba);
        let mut decoder = VulkanVideoDecoder::open(&path, index, &device)?;
        let mut converter = VulkanColour::default();
        let rgba = converter.rgba(decoder.frame(frame)?)?;
        assert_eq!(rgba.pts(), pts);
        let texture = sampled_texture(&ctx, rgba)?;
        drop((decoder, converter, device));
        let colour = lumit_gpu::ColourEngine::new(&ctx);
        let linear = colour.linearise_video(&ctx, &texture, None);
        let shown = colour.display(&ctx, &linear, lumit_gpu::DisplayParams::NEUTRAL);
        let actual = colour.readback8(&ctx, &shown)?;
        let expected = reference.frame_rgba(frame, None)?.narrowed();
        assert_eq!(actual.len(), expected.rgba.len());
        let worst = actual
            .iter()
            .zip(&expected.rgba)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .ok_or("empty video")?;
        assert!(worst <= 1, "composited RGB differs by {worst}");
        eprintln!("frame {frame}, rendered through Vulkan, maximum channel difference {worst}/255");
        Ok(())
    }
}
