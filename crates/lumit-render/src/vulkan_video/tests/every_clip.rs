use super::{media_device, sampled_texture};
use lumit_gpu::{ColourEngine, DisplayParams, GpuContext};
use lumit_media::decode::vulkan::{colour::VulkanColour, VulkanVideoDecoder};
use lumit_media::decode::VideoDecoder;
use std::path::{Path, PathBuf};
use std::process::Command;

type Failure = Box<dyn std::error::Error>;

const SMALL: &str = "testsrc2=s=512x512:r=30:d=2";
const WIDE: &str = "testsrc2=s=640x368:r=30:d=3";
const BUSY: &str = "mandelbrot=s=1280x720:r=30,trim=duration=1.5";
const HD: &str = "testsrc2=s=1920x1080:r=30:d=2";
const FAST: &str = "testsrc2=s=1920x1080:r=60:d=1";
const LARGE: &str = "testsrc2=s=3840x2160:r=30:d=0.7";

const AOM: &str = "-pix_fmt yuv420p -c:v libaom-av1 -cpu-used 8 -threads 4";
const SVT: &str = "-pix_fmt yuv420p -c:v libsvtav1";
const NVENC: &str = "-pix_fmt yuv420p -c:v av1_nvenc";
const X264: &str = "-pix_fmt yuv420p -c:v libx264 -x264-params";
const X265: &str = "-pix_fmt yuv420p -c:v libx265 -x265-params";
const TEN: &str = "-pix_fmt yuv420p10le -c:v libx265 -x265-params";
const VPX: &str = "-pix_fmt yuv420p -c:v libvpx-vp9";

const CLIPS: &[(&str, &str, &str, &str)] = &[
    ("av1-one-tile.mkv", SMALL, AOM, "-tiles 1x1"),
    ("av1-four-tiles.mkv", SMALL, AOM, "-tiles 2x2"),
    ("av1-eight-tiles.mkv", SMALL, AOM, "-tiles 2x4 -g 20 -aom-params enable-ref-frame-mvs=1"),
    ("av1-resilient.mkv", SMALL, AOM, "-tiles 2x4 -aom-params enable-ref-frame-mvs=1 -error-resilience default"),
    ("av1-eight-tiles-hd.mkv", HD, AOM, "-tiles 4x2"),
    ("av1-switches.mkv", SMALL, AOM, "-tiles 2x4 -lag-in-frames 0 -aom-params enable-ref-frame-mvs=1:sframe-dist=5:sframe-mode=1"),
    ("av1-svt.mkv", HD, SVT, "-preset 10"),
    ("av1-svt-tiles.mkv", HD, SVT, "-preset 10 -svtav1-params tile-columns=2:tile-rows=1"),
    ("av1-svt-slow.mkv", SMALL, SVT, "-preset 3 -svtav1-params tile-columns=2:tile-rows=1"),
    ("av1-svt-short.mkv", SMALL, SVT, "-g 15 -preset 7 -svtav1-params tile-columns=2:tile-rows=1:scm=0"),
    ("av1-10-bit.mkv", SMALL, "-pix_fmt yuv420p10le -c:v libsvtav1", "-preset 9 -svtav1-params tile-columns=2:tile-rows=1"),
    ("av1-card.mkv", SMALL, NVENC, "-g 15"),
    ("av1-card-tiles.mkv", SMALL, NVENC, "-tile-columns 4 -tile-rows 2 -g 15"),
    ("av1-card-4k.mkv", LARGE, NVENC, "-g 15"),
    ("h264.mp4", SMALL, X264, "keyint=30:bframes=3"),
    ("h264-slices.mp4", BUSY, X264, "slices=8:bframes=4:b-pyramid=normal:ref=5:keyint=20"),
    ("h264-open.mp4", WIDE, X264, "open-gop=1:bframes=5:keyint=15:min-keyint=15:scenecut=0"),
    ("h264-open-refs.mp4", WIDE, X264, "ref=12:bframes=8:b-pyramid=normal:keyint=25:open-gop=1:b-adapt=0:scenecut=0"),
    ("h264-open-long.mp4", WIDE, X264, "open-gop=1:bframes=3:keyint=30:scenecut=0"),
    ("h264-open-fields.mp4", WIDE, X264, "tff=1:bframes=3:ref=6:keyint=25:open-gop=1"),
    ("h264-fields.mp4", WIDE, X264, "tff=1:bframes=3:keyint=30"),
    ("h264-cavlc.mp4", BUSY, X264, "cabac=0:8x8dct=0:bframes=0:ref=1:slices=4"),
    ("h264-all-keys.mp4", WIDE, X264, "keyint=1"),
    ("h264-refresh.mp4", WIDE, X264, "intra-refresh=1:keyint=25:bframes=0"),
    ("h264-sixteen-refs.mp4", WIDE, X264, "ref=16:bframes=8:b-pyramid=normal:keyint=60"),
    ("h264-hd.mp4", FAST, X264, "ref=4:bframes=8:b-adapt=2:weightp=2:keyint=60"),
    ("hevc.mp4", SMALL, X265, "keyint=30"),
    ("hevc-slices.mp4", BUSY, X265, "slices=4:bframes=4:keyint=20"),
    ("hevc-open.mp4", WIDE, X265, "open-gop=1:bframes=6:b-pyramid=1:keyint=15:min-keyint=15:scenecut=0"),
    ("hevc-open-refs.mp4", WIDE, X265, "ref=6:bframes=12:keyint=30:open-gop=1:scenecut=0"),
    ("hevc-rows.mp4", FAST, X265, "wpp=1:ref=5:bframes=8:keyint=60:weightb=1"),
    ("hevc-small-blocks.mp4", WIDE, X265, "bframes=0:ref=1:no-sao=1:no-wpp=1:ctu=16"),
    ("hevc-lossless.mp4", BUSY, X265, "lossless=1:keyint=20"),
    ("hevc-10-bit.mp4", SMALL, TEN, "keyint=30"),
    ("hevc-10-bit-open.mp4", BUSY, TEN, "open-gop=1:keyint=15:scenecut=0:slices=2:rd=3"),
    ("vp9.webm", SMALL, VPX, "-deadline realtime -cpu-used 8 -g 30"),
    ("vp9-tiles.webm", HD, VPX, "-tile-columns 2 -tile-rows 2 -frame-parallel 0 -auto-alt-ref 1 -lag-in-frames 16 -cpu-used 6 -g 25"),
    ("vp9-parallel.webm", BUSY, VPX, "-frame-parallel 1 -error-resilient 1 -cpu-used 8 -deadline realtime"),
    ("prores.mov", SMALL, "-pix_fmt yuv422p10le -c:v prores_ks", "-profile:v 2"),
];

fn made(clip: &(&str, &str, &str, &str), dir: &Path) -> Option<PathBuf> {
    let (name, source, encoder, settings) = *clip;
    let path = dir.join(name);
    if path.exists() {
        return Some(path);
    }
    let whole = Command::new(lumit_media::index::tests_support::ffmpeg_bin()?)
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", source])
        .args(encoder.split(' ').chain(settings.split(' ')))
        .arg(&path)
        .status()
        .is_ok_and(|status| status.success());
    if !whole {
        let _ = std::fs::remove_file(&path);
    }
    whole.then_some(path)
}

fn wrong(
    want: &[Vec<u8>],
    order: &[usize],
    mut frame: impl FnMut(usize) -> Result<Vec<u8>, Failure>,
) -> Vec<usize> {
    let near = |a: &[u8], b: &[u8]| {
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.abs_diff(*b) <= 1)
    };
    let mut off = order.to_vec();
    off.retain(|&n| !frame(n).is_ok_and(|got| near(&got, &want[n])));
    off
}

#[test]
#[ignore = "decodes every clip on the preferred card, a few minutes"]
fn every_clip_reads_as_it_does_on_the_processor() -> Result<(), Failure> {
    let ctx = GpuContext::headless()?;
    lumit_media::decode::report_hardware_to(|line| eprintln!("{line}"));
    let device = media_device(&ctx).ok();
    let spare = tempfile::tempdir()?;
    let dir = std::env::var_os("LUMIT_CLIPS").map_or(spare.path().to_owned(), PathBuf::from);
    let only = std::env::var("LUMIT_CLIP").unwrap_or_default();
    let mut faults = Vec::new();
    for clip in CLIPS.iter().filter(|clip| clip.0.contains(&only)) {
        let name = clip.0;
        let Some(path) = made(clip, &dir) else {
            eprintln!("{name}: skipped, not encoded here");
            continue;
        };
        let index = lumit_media::index::load_or_build_index(&path, None)?;
        let count = index.frame_count();
        let mut software = VideoDecoder::open_with(&path, index.clone(), false)?;
        let want = (0..count)
            .map(|n| Ok(software.frame_rgba(n, None)?.narrowed().rgba))
            .collect::<Result<Vec<_>, lumit_media::MediaError>>()?;
        let every: Vec<_> = (0..count).collect();
        let jumps: Vec<_> = (0..30).map(|i| (i * 7919 + 3 * i * i) % count).collect();
        for (way, order) in [("in order", every), ("jumping", jumps)] {
            let mut reader = VideoDecoder::open_with(&path, index.clone(), true)?;
            let off = wrong(&want, &order, |n| {
                Ok(reader.frame_rgba(n, None)?.narrowed().rgba)
            });
            let on = if reader.is_hardware() {
                "card"
            } else {
                "processor"
            };
            let mut said = format!("{name} {way}: read back from the {on}, wrong {off:?}");
            let mut fault = !off.is_empty();
            let resident = (device.as_ref())
                .and_then(|d| VulkanVideoDecoder::open(&path, index.clone(), &d.reference()).ok());
            if let Some(mut video) = resident {
                let mut converter = VulkanColour::default();
                let colour = ColourEngine::new(&ctx);
                let off = wrong(&want, &order, |n| {
                    let texture = sampled_texture(&ctx, converter.rgba(video.frame(n)?)?)?;
                    let linear = colour.linearise_video(&ctx, &texture, None);
                    let shown = colour.display(&ctx, &linear, DisplayParams::NEUTRAL);
                    Ok(colour.readback8(&ctx, &shown)?)
                });
                fault |= !off.is_empty();
                said += &format!("; kept on the card, wrong {off:?}");
            }
            eprintln!("{said}");
            if fault {
                faults.push(said);
            }
        }
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
    Ok(())
}
