use super::*;
use lumit_audio::plan::{MixNode, PlacedClip, PlanRack};
use lumit_audio::rack::{RackOpener, RackRing, RackSidechain, RackStream};
use lumit_audio::stream::Source;
use lumit_media::audio::AudioBuffer;

const DELAY: usize = 96_007;

struct Echo {
    samples: Vec<f32>,
    cursor: usize,
}

impl RackStream for Echo {
    fn latency(&self) -> u32 {
        0
    }
    fn tail(&self) -> u32 {
        DELAY as u32
    }
    fn process(&mut self, _: &[f32], _: &mut [f32], _: i64) -> bool {
        false
    }
    fn process_routed(
        &mut self,
        input: &[f32],
        taps: &[RackSidechain],
        out: &mut [f32],
        _: i64,
    ) -> bool {
        let Some(key) = taps.iter().find(|tap| tap.effect == 17) else {
            return false;
        };
        for ((sample, gain), dest) in input.iter().zip(&key.samples).zip(out) {
            *dest = self.samples[self.cursor];
            self.samples[self.cursor] = sample * (1. - gain);
            self.cursor = (self.cursor + 1) % self.samples.len();
        }
        true
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

struct Open;
impl RackOpener for Open {
    fn identity(&self) -> u64 {
        17
    }
    fn open(&self, _: u32, _: bool) -> Option<Box<dyn RackStream>> {
        Some(Box::new(Echo {
            samples: vec![0.; DELAY * 2],
            cursor: 0,
        }))
    }
}

#[test]
fn the_bus_shows_the_input_and_the_master_keeps_a_sidechained_tail_after_an_edit(
) -> Result<(), Box<dyn std::error::Error>> {
    let rate = 48000;
    let frames = DELAY + 12500;
    let build = |gain| {
        let clip = |v| PlacedClip {
            source: Source::whole(Arc::new(AudioBuffer {
                rate,
                samples: vec![v; 2],
            })),
            start_frame: 0,
            src_start: 0,
            len: 1,
            gain: [1.; 2],
            envelope: None,
            node: 0,
            silent: false,
        };
        let mut plan = MixPlan::single(vec![clip(0.4), clip(gain)], frames);
        plan.clips[1].node = 1;
        plan.nodes = vec![
            MixNode {
                out: Some(2),
                ..Default::default()
            },
            MixNode::default(),
            MixNode {
                rack: Some(0),
                ..Default::default()
            },
        ];
        plan.racks = vec![PlanRack {
            node: 2,
            input_clip: None,
            sidechains: vec![(17, 1)],
            opener: Arc::new(Open),
            ring: Arc::new(RackRing::new(rate)),
        }];
        plan.finish().map(Arc::new)
    };
    let mut index = MixPeaks::new([2])?;
    let mut writer = index.writer(build(0.25).map_err(|_| "mix")?, rate);
    for (key, echo) in [(0.25, 0.3), (0.5, 0.2)] {
        if writer.frames > 0 {
            (index, writer) = writer.restart(index, &[2], build(key).map_err(|_| "mix")?, rate)?;
            assert_eq!(writer.frames, 0);
        }
        while writer.frames < frames {
            writer.step(&index, frames)?;
        }
        let seconds = |n: usize| n as f64 / f64::from(rate);
        let sample = |node, at: usize| {
            index.read(
                node,
                seconds(at),
                seconds(at) + 0.875 / f64::from(rate),
                1,
                rate,
                frames,
            )
        };
        assert!((sample(Some(2), 0)?[2] - 0.4).abs() < 1e-5);
        assert!((sample(None, 0)?[2] - key).abs() < 1e-5);
        assert_eq!(sample(Some(2), DELAY)?[2], 0.);
        assert!((sample(None, DELAY)?[2] - echo).abs() < 1e-5);
        let wide = index.read(None, seconds(25000), seconds(frames), 1, rate, frames)?;
        assert!((wide[1] - echo).abs() < 1e-5);
    }
    Ok(())
}
