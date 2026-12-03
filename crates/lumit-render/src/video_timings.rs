use lumit_gpu::{ColourEngine, DisplayParams, GpuContext};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Same source frames, presentation colour pass and GPU completion boundary
/// for both backends. This measures the render stage, excluding Flutter/WSI.
#[test]
#[ignore = "requires LUMIT_VULKAN_TEST_MEDIA and the intended GPU"]
fn vod_decode_to_display_timings() {
    let path = PathBuf::from(std::env::var_os("LUMIT_VULKAN_TEST_MEDIA").unwrap());
    let cache = std::env::var_os("LUMIT_VULKAN_TEST_INDEX").map(PathBuf::from);
    let at = Instant::now();
    let ctx = GpuContext::headless().unwrap();
    let colour = ColourEngine::new(&ctx);
    let init = at.elapsed();
    let index = lumit_media::index::load_or_build_index(&path, cache.as_deref()).unwrap();
    let n = index.frame_count();
    assert!(n > 180);
    let at = Instant::now();
    #[cfg(feature = "desktop-vulkan")]
    let mut source = {
        use lumit_media::decode::vulkan::{VulkanColour, VulkanVideoDecoder};
        let device = crate::vulkan_video::media_device(&ctx).unwrap();
        let mut reader = VulkanVideoDecoder::open(&path, index, &device.reference()).unwrap();
        let mut conv = VulkanColour::default();
        let ctx = &ctx;
        move |f| {
            crate::vulkan_video::sampled_texture(ctx, conv.rgba(reader.frame(f).unwrap()).unwrap())
                .unwrap()
        }
    };
    #[cfg(not(feature = "desktop-vulkan"))]
    let mut source = {
        let mut reader = lumit_media::decode::VideoDecoder::open(&path, index).unwrap();
        let (ctx, colour) = (&ctx, &colour);
        move |f| {
            let frame = reader.frame_rgba(f, None).unwrap();
            colour.upload_srgb8(ctx, &frame.rgba, frame.width, frame.height)
        }
    };
    let open = at.elapsed();
    let mut render = |f| {
        let linear = colour.linearise(&ctx, &source(f));
        colour.display(&ctx, &linear, DisplayParams::NEUTRAL)
    };
    let before = Instant::now();
    let first = render(0);
    ctx.settle();
    let first_ms = before.elapsed().as_secs_f64() * 1000.0;
    let digest = |texture| blake3::hash(&colour.readback8(&ctx, texture).unwrap());
    let first_hash = digest(&first);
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
        let _shown = render(f);
        ctx.settle();
        seeks.push(before.elapsed());
    }
    let before = Instant::now();
    let mut last = None;
    for f in n / 2 + 1..=n / 2 + 120 {
        last = Some(render(f));
        // Bound in-flight work exactly the same way on both backends.
        if (f - n / 2) % 3 == 0 {
            ctx.settle();
        }
    }
    let elapsed = before.elapsed();
    let last_hash = digest(last.as_ref().unwrap());
    let mut sorted = seeks.clone();
    sorted.sort();
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    eprintln!("GPU init {:.2} ms, decoder open {:.2} ms, first completed frame {first_ms:.2} ms; seek ms {:?}, middle pair mean {:.2} ms, playback {:.1} fps; checksums {first_hash} {last_hash}",ms(init),ms(open),seeks.iter().copied().map(ms).collect::<Vec<_>>(),(ms(sorted[3])+ms(sorted[4]))/2.0,120.0/elapsed.as_secs_f64());
}
