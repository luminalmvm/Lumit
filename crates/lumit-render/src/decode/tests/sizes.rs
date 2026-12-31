use super::*;
use lumit_media::decode::{depth, DecodedFrame, PixelFormat};

const SIZE: (u32, u32) = (8, 4);
const OTHERS: [(u32, u32); 3] = [(4, 2), (16, 8), (4, 8)];

fn halves(width: u32, height: u32, left: u8, right: u8) -> DecodedFrame {
    let across = (0..width * height).map(|n| n % width < width / 2);
    let shades = across.map(|is_left| if is_left { left } else { right });
    DecodedFrame {
        width,
        height,
        rgba: shades.flat_map(|v| [v, v, v, 255]).collect(),
        format: PixelFormat::Srgb8,
    }
}

fn job(item: Uuid) -> CompJob {
    CompJob {
        layer: Uuid::now_v7(),
        needs_host: true,
        at: 0.0,
        item,
        source: lumit_media::sequence::MediaSource::file("run.png"),
        source_frame: 0,
        target_width: None,
        natural_w: SIZE.0,
        natural_h: SIZE.1,
        blend: None,
        flow: None,
        temporal: Vec::new(),
        flow_neighbours: Vec::new(),
        share: 1.0,
        slate: false,
        channels: None,
        shutter: Vec::new(),
        shutter_flow: None,
        cuts: Vec::new(),
    }
}

fn decoded(frames: Vec<DecodedFrame>, change: impl FnOnce(&mut CompJob)) -> CompLayerPixels {
    let mut job = job(Uuid::now_v7());
    let mut pool = DecodePool::new();
    for (n, frame) in frames.into_iter().enumerate() {
        pool.preload(job.item, &job.source, n, None, frame);
    }
    change(&mut job);
    let mut made = pool
        .decode_comp(Uuid::now_v7(), 0, &[job], 0, &|_| {})
        .unwrap();
    made.layers.remove(0)
}

fn assert_halves(rgba: &[u8], (left, right): (u8, u8), what: (u32, u32)) {
    let (w, h) = (SIZE.0 as usize, SIZE.1 as usize);
    assert_eq!(rgba.len(), w * h * 4, "{what:?}");
    for row in rgba.chunks_exact(w * 4) {
        assert_eq!(row[..4], [left, left, left, 255], "{what:?}");
        assert_eq!(row[w * 4 - 4..], [right, right, right, 255], "{what:?}");
    }
}

#[test]
fn a_blend_with_a_picture_of_another_size_fills_the_frame() {
    for (w, h) in OTHERS {
        let frames = vec![halves(SIZE.0, SIZE.1, 0, 100), halves(w, h, 200, 0)];
        let layer = decoded(frames, |job| job.blend = Some((1, 0.5)));
        assert_eq!((layer.width, layer.height), SIZE);
        assert_halves(layer.source.host().unwrap(), (100, 50), (w, h));
    }
}

#[test]
fn a_neighbour_of_another_size_or_depth_is_brought_to_the_frame() {
    let mut frames = vec![halves(SIZE.0, SIZE.1, 0, 0)];
    frames.extend(OTHERS.map(|(w, h)| halves(w, h, 40, 200)));
    let eight = halves(SIZE.0, SIZE.1, 40, 200);
    frames.push(DecodedFrame {
        rgba: depth::srgb16_of_bytes(&eight.rgba),
        format: PixelFormat::Srgb16,
        ..eight
    });
    let layer = decoded(frames, |job| {
        job.temporal = (1..=4).map(|n| (n as i32, n)).collect();
    });
    assert_eq!(layer.temporal.len(), 4);
    for (offset, rgba) in &layer.temporal {
        assert_halves(rgba, (40, 200), (*offset as u32, 0));
    }
}

#[test]
fn a_shutter_moment_of_another_depth_is_read_as_its_own() {
    let eight = halves(SIZE.0, SIZE.1, 40, 200);
    let sixteen = DecodedFrame {
        rgba: depth::srgb16_of_bytes(&eight.rgba),
        format: PixelFormat::Srgb16,
        ..eight
    };
    let frames = vec![halves(SIZE.0, SIZE.1, 0, 0), sixteen];
    let layer = decoded(frames, |job| {
        job.shutter = vec![ShutterSample {
            offset: 0.5,
            source_frame: 1,
            blend: None,
        }];
    });
    let moment = layer.shutter[0].1.as_ref().unwrap();
    assert_eq!(moment.format, PixelFormat::Srgb8);
    assert_halves(moment.source.host().unwrap(), (40, 200), (1, 0));
}
