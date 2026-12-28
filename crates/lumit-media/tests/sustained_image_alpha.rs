#![cfg(not(target_arch = "wasm32"))]

use lumit_media::encode::{
    image_alpha::{read, ImageAlpha},
    sequence_frame_path, BitDepth, ColourTags, ImageFormat, ImageSequenceEncoder,
};
use std::time::{Duration, Instant};

#[test]
#[ignore = "ten-minute image encoder stress test, run with --release --ignored --nocapture"]
#[allow(clippy::unwrap_used)]
fn sustained_image_alpha() {
    const W: u32 = 1920;
    const H: u32 = 1080;
    const FRAMES: usize = 6;
    let dir = tempfile::tempdir().unwrap();
    let mut rgba = Vec::with_capacity((W * H * 4) as usize);
    let mut floats = Vec::with_capacity((W * H * 16) as usize);
    for y in 0..H {
        for x in 0..W {
            let pixel = [
                (x / 8) as u8,
                (y / 5) as u8,
                ((x + y) / 16) as u8,
                ((x ^ y) / 8) as u8,
            ];
            rgba.extend_from_slice(&pixel);
            for channel in pixel {
                floats.extend_from_slice(&(f32::from(channel) / 255.0).to_le_bytes());
            }
        }
    }
    let start = Instant::now();
    for cycle in 0.. {
        let mode = if cycle % 2 == 0 {
            ImageAlpha::Straight
        } else {
            ImageAlpha::Premultiplied
        };
        for (name, format, depth, pixels) in [
            ("shot.png", ImageFormat::Png, BitDepth::Eight, &rgba),
            ("shot.tiff", ImageFormat::Tiff, BitDepth::Eight, &rgba),
            ("shot.exr", ImageFormat::Exr, BitDepth::Half, &floats),
        ] {
            let path = dir.path().join(name);
            for tagged in [cycle % 4 < 2, cycle % 4 >= 2] {
                let t = Instant::now();
                let mut enc =
                    ImageSequenceEncoder::open(&path, format, W, H, 30, 1, depth, ColourTags::Srgb)
                        .unwrap();
                if tagged {
                    enc = enc.with_alpha(&path, format, mode);
                }
                for _ in 0..FRAMES {
                    enc.write_rgba(pixels).unwrap();
                }
                enc.finish().unwrap();
                drop(enc);
                let elapsed = t.elapsed().as_micros();
                for index in 1..=FRAMES {
                    let file = sequence_frame_path(&path, index);
                    assert_eq!(read(&file), tagged.then_some(mode));
                }
                println!(
                    "batch,{cycle},{format:?},{mode:?},{tagged},{FRAMES},{elapsed},{}",
                    start.elapsed().as_millis()
                );
            }
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), FRAMES * 3);
        if start.elapsed() >= Duration::from_secs(600) {
            break;
        }
    }
}
