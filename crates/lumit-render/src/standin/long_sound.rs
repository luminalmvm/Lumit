#![allow(clippy::unwrap_used)]

use super::*;
use std::io::Write;

const SECONDS: usize = 40;

fn recording(path: &Path, last_second: f32) {
    let settings = VideoSettings {
        codec: VideoCodec::QtAnimation,
        width: 64,
        height: 64,
        fps_num: 1,
        fps_den: 1,
        bit_rate: None,
        max_rate: None,
        cbr: false,
        colour: ColourTags::default(),
        depth: lumit_media::encode::BitDepth::Eight,
    };
    let sound = AudioSettings {
        rate: SOUND_RATE,
        bit_rate: 0,
        codec: AudioCodec::PcmS16,
        channels: 2,
    };
    let mut enc = Encoder::open(path, Some(&settings), Some(&sound), &Metadata::new()).unwrap();
    let picture = [200u8, 40, 40, 255, 0, 0, 0, 0].repeat(64 * 64 / 2);
    for second in 1..=SECONDS {
        let level = if second == SECONDS { last_second } else { 0.0 };
        let heard: Vec<f32> = (0..SOUND_RATE)
            .flat_map(|n| [(n as f32 * 0.05).sin() * level; 2])
            .collect();
        enc.write_rgba(&picture).unwrap();
        enc.write_audio(&heard).unwrap();
    }
    enc.finish().unwrap();
}

#[test]
fn the_sound_of_a_long_clip_is_read_as_its_frames_go_by() {
    let dir = tempfile::tempdir().unwrap();
    let [source, louder] = ["recording.mov", "louder.mov"].map(|name| dir.path().join(name));
    recording(&source, 0.0);
    recording(&louder, 0.5);
    let louder = std::fs::read(louder).unwrap();
    assert_eq!(std::fs::read(&source).unwrap().len(), louder.len());

    let made = dir.path().join("made").with_extension(extension(&source));
    let go = AtomicBool::new(false);
    let mut save_over_the_end = |done: usize, _: usize| {
        if done == 1 {
            let mut file = std::fs::File::options().write(true).open(&source).unwrap();
            file.write_all(&louder).unwrap();
        }
    };
    transcode(
        &source,
        &made,
        None,
        Smaller::NOT,
        &go,
        &mut save_over_the_end,
    )
    .unwrap();

    let heard = lumit_media::audio::decode_all(&made, SOUND_RATE).unwrap();
    let starts = heard.samples.iter().position(|s| s.abs() > 0.1).unwrap();
    let starts = starts as f64 / f64::from(SOUND_RATE * 2);
    let wanted = (SECONDS - 1) as f64;
    assert!((starts - wanted).abs() < 0.05, "heard at {starts}");
}
