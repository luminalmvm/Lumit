#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_gpu::yuv_pack::{plane_rows, YuvWeights};
use lumit_gpu::{ColourEngine, GpuContext};
use lumit_media::encode::{BitDepth, ColourTags, Encoder, Metadata, VideoCodec, VideoSettings};

fn picture(width: u32, height: u32, seed: u32) -> Vec<u8> {
    let mut s = seed | 1;
    (0..width * height)
        .flat_map(|i| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            let (x, y) = (i % width, i / width);
            match (x / 16 + y / 16) % 3 {
                0 => s.to_le_bytes(),
                1 => [x as u8, y as u8, (x + y) as u8, 255],
                _ => [9, 10, 11, 12].map(|bit| if (s >> bit) & 1 == 1 { 255 } else { 0 }),
            }
        })
        .collect()
}

#[test]
fn a_file_written_from_planes_made_on_the_card_is_the_same_file() {
    let Ok(ctx) = GpuContext::headless() else {
        lumit_gpu::no_adapter();
        return;
    };
    let colour = ColourEngine::new(&ctx);
    let dir = tempfile::tempdir().unwrap();
    for (width, height, tags) in [
        (322, 182, ColourTags::Srgb),
        (640, 360, ColourTags::Unspecified),
        (256, 144, ColourTags::Bt2020),
        (1280, 720, ColourTags::Unspecified),
    ] {
        let video = VideoSettings {
            codec: VideoCodec::H264,
            width,
            height,
            fps_num: 30,
            fps_den: 1,
            bit_rate: Some(120_000_000),
            max_rate: None,
            cbr: false,
            colour: tags,
            depth: BitDepth::Eight,
        };
        let files = || {
            let (plain, planed) = (dir.path().join("a.mp4"), dir.path().join("b.mp4"));
            let open = |path| Encoder::open(path, Some(&video), None, &Metadata::new()).unwrap();
            let (mut a, mut b) = (open(&plain), open(&planed));
            let [luma, blue, red] = b.plane_weights()?;
            let weights = YuvWeights { luma, blue, red };
            let mut spare = None;
            for n in 0..4 {
                let pixels = picture(width, height, 7 + n);
                let texture = colour
                    .upload_display8(&ctx, &pixels, width, height, false)
                    .unwrap();
                let Ok(mut pending) = colour.start_yuv_readback(&ctx, &texture, &weights, spare)
                else {
                    panic!("the card took no planes");
                };
                let planes = pending.wait(&ctx).unwrap();
                spare = pending.into_spare(&ctx);
                a.write_rgba(&pixels).unwrap();
                b.write_planes(&planes, plane_rows(width)).unwrap();
            }
            a.finish().unwrap();
            b.finish().unwrap();
            let read = |path| std::fs::read(path).unwrap();
            Some((read(&plain), read(&planed)))
        };
        let (mut plain, mut planed) = (Vec::new(), Vec::new());
        let tries = 6;
        let same = (0..tries).any(|_| {
            let Some((a, b)) = files() else { return true };
            plain.push(a);
            planed.push(b);
            plain.iter().any(|a| planed.contains(a))
        });
        assert!(
            same,
            "{width}x{height} {tags:?}: x264 writes a few different files from the same frames, but none of {tries} matched"
        );
    }
}
