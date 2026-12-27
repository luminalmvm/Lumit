use lumit_gpu::{ColourEngine, DisplayParams, GpuContext};
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[test]
#[ignore = "requires LUMIT_VULKAN_TEST_MEDIA and the intended GPU"]
fn vod_decode_to_display_timings() -> Result<(), Box<dyn std::error::Error>> {
    let path =
        PathBuf::from(std::env::var_os("LUMIT_VULKAN_TEST_MEDIA").ok_or("missing test media")?);
    let cache = std::env::var_os("LUMIT_VULKAN_TEST_INDEX").map(PathBuf::from);
    let at = Instant::now();
    let ctx = GpuContext::headless()?;
    let colour = ColourEngine::new(&ctx);
    let init = at.elapsed();
    let index = lumit_media::index::load_or_build_index(&path, cache.as_deref())?;
    let n = index.frame_count();
    assert!(n > 180);
    let at = Instant::now();
    #[cfg(feature = "desktop-vulkan")]
    let mut source = {
        use lumit_media::decode::vulkan::{colour::VulkanColour, VulkanVideoDecoder};
        let device = crate::vulkan_video::media_device(&ctx)?;
        let mut reader = VulkanVideoDecoder::open(&path, index, &device.reference())?;
        let mut conv = VulkanColour::default();
        let ctx = &ctx;
        move |f| crate::vulkan_video::sampled_texture(ctx, conv.rgba(reader.frame(f)?)?)
    };
    #[cfg(not(feature = "desktop-vulkan"))]
    let mut source = {
        let mut reader = lumit_media::decode::VideoDecoder::open(&path, index)?;
        let (ctx, colour) = (&ctx, &colour);
        move |f| {
            let frame = reader.frame_rgba(f, None)?;
            Ok::<_, lumit_media::MediaError>(colour.upload_srgb8(
                ctx,
                &frame.rgba,
                frame.width,
                frame.height,
            ))
        }
    };
    let open = at.elapsed();
    let mut render = |f| {
        let linear = colour.linearise_video(&ctx, &source(f)?, None);
        Ok::<_, lumit_media::MediaError>(colour.display(&ctx, &linear, DisplayParams::NEUTRAL))
    };
    let before = Instant::now();
    let first = render(0)?;
    ctx.settle();
    let first_ms = before.elapsed().as_secs_f64() * 1000.0;
    let digest = |texture| colour.readback8(&ctx, texture).map(|p| blake3::hash(&p));
    let first_hash = digest(&first)?;
    let mut seeks = Vec::new();
    for f in [
        n / 50,
        n / 2,
        n - n / 50 - 1,
        n / 2,
        n / 5,
        n / 8,
        n * 7 / 8,
        n / 2,
    ] {
        let before = Instant::now();
        let _shown = render(f)?;
        ctx.settle();
        seeks.push(before.elapsed());
    }
    let before = Instant::now();
    let mut last = None;
    for f in n / 2 + 1..=n / 2 + 120 {
        last = Some(render(f)?);
        if (f - n / 2) % 3 == 0 {
            ctx.settle();
        }
    }
    let elapsed = before.elapsed();
    let last_hash = digest(last.as_ref().ok_or("no frame")?)?;
    let mut sorted = seeks.clone();
    sorted.sort();
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    use std::io::Write;
    writeln!(std::io::stderr(), "GPU init {:.2} ms, decoder open {:.2} ms, first completed frame {first_ms:.2} ms; seek ms {:?}, middle pair mean {:.2} ms, playback {:.1} fps; checksums {first_hash} {last_hash}",ms(init),ms(open),seeks.iter().copied().map(ms).collect::<Vec<_>>(),(ms(sorted[3])+ms(sorted[4]))/2.0,120.0/elapsed.as_secs_f64())?;
    Ok(())
}
