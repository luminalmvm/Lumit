#![allow(unsafe_code, clippy::unwrap_used)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

use lumit_media::encode::audio_codec::AudioCodec;
use lumit_media::encode::{
    AudioSettings, BitDepth, ColourTags, Encoder, Metadata, VideoCodec, VideoSettings,
};
use lumit_render::standin::{transcode, Smaller};

struct Counted;

static LIVE: AtomicUsize = AtomicUsize::new(0);
static MOST: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let live = LIVE.fetch_add(layout.size(), Relaxed) + layout.size();
        MOST.fetch_max(live, Relaxed);
        System.alloc(layout)
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Relaxed);
        System.dealloc(at, layout);
    }
}

#[global_allocator]
static HEAP: Counted = Counted;

const RATE: usize = 48_000;
const SECONDS: usize = 20;

#[test]
fn a_stand_in_never_holds_the_whole_of_its_sound() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("shot.mov");
    let video = VideoSettings {
        codec: VideoCodec::ProRes422,
        width: 320,
        height: 240,
        fps_num: 10,
        fps_den: 1,
        bit_rate: None,
        max_rate: None,
        cbr: false,
        colour: ColourTags::default(),
        depth: BitDepth::Eight,
    };
    let audio = AudioSettings {
        rate: RATE as u32,
        bit_rate: 0,
        codec: AudioCodec::PcmS16,
        channels: 2,
    };
    let mut clip = Encoder::open(&source, Some(&video), Some(&audio), &Metadata::new()).unwrap();
    for _ in 0..4 {
        clip.write_rgba(&[90u8, 160, 200, 255].repeat(320 * 240))
            .unwrap();
    }
    for _ in 0..SECONDS {
        clip.write_audio(&vec![0.1; RATE * 2]).unwrap();
    }
    clip.finish().unwrap();
    drop(clip);

    let made = dir.path().join("stand-in.mp4");
    let before = LIVE.load(Relaxed);
    MOST.store(before, Relaxed);
    let go = AtomicBool::new(false);
    transcode(&source, &made, None, Smaller::NOT, &go, &mut |_, _| {}).unwrap();
    let more = MOST.load(Relaxed).saturating_sub(before);

    let whole = SECONDS * RATE * 2 * std::mem::size_of::<f32>();
    assert!(more < whole / 2, "{more} bytes for a sound of {whole}");
    let probe = lumit_media::probe::probe(&made).unwrap();
    assert!((probe.duration_seconds - SECONDS as f64).abs() < 0.1);
}
