use super::{SoundReader, PAGE, PEAK_RATE};
use lumit_audio::stream::checks::{Builder, Checks};

pub(super) struct CheckedReader {
    pub sound: SoundReader,
    checks: Box<Builder>,
}

impl CheckedReader {
    pub(super) fn new(sound: SoundReader) -> Self {
        Self {
            sound,
            checks: Box::new(Builder::new(PEAK_RATE)),
        }
    }

    pub(super) fn read_page(&mut self, start: u64) -> Option<(Vec<f32>, Option<Checks>)> {
        let (pcm, exact) = self.sound.read(start, PAGE, false).ok()?;
        let checks = if exact {
            self.checks.observe(start, &pcm, pcm.len() < PAGE * 2)
        } else {
            None
        };
        Some((pcm, checks))
    }
}
