use super::*;
use lumit_audio::block::MixWork;
use lumit_audio::plan::{MixNode, MixPlan, PlacedClip, PlanRack};
use lumit_audio::rack::{RackPuller, RackRing};

#[test]
fn a_shifted_voice_is_whole_from_the_moment_playback_jumps_to() {
    let rate = 48_000;
    let frames = rate as usize * 2;
    let plan = MixPlan {
        clips: vec![PlacedClip {
            source: Source::whole(tone(rate, frames, 0.5)),
            start_frame: 0,
            src_start: 0,
            len: frames,
            gain: [1.0; 2],
            envelope: None,
            node: 0,
            silent: false,
        }],
        nodes: vec![MixNode {
            rack: Some(0),
            ..MixNode::default()
        }],
        racks: vec![PlanRack {
            node: 0,
            input_clip: None,
            sidechains: Vec::new(),
            opener: Arc::new(crate::mix::rack_stream::NodeRack::new(
                audio_rack("audio_pitch_shift", &[("semitones", 7.0)]),
                0,
            )),
            ring: Arc::new(RackRing::new(rate)),
        }],
        total_frames: frames,
        ..MixPlan::default()
    }
    .finish()
    .unwrap();
    let mut work = MixWork::new(rate);
    work.set_limiter(false);
    let mut out = vec![0.0f32; 512 * 2];
    for offline in [true, false] {
        let mut racks = RackPuller::new(rate, offline);
        for start in [60_123, 24_077] {
            for block in 0..8 {
                let at = start + block * 512;
                plan.mix_block(at, &mut out, &mut work, &mut racks, None, None);
                let level = (out.iter().map(|s| s * s).sum::<f32>() / 1024.0).sqrt();
                assert!(
                    (level - 0.35).abs() < 0.04,
                    "offline {offline}, {at}: {level}"
                );
            }
        }
    }
}
