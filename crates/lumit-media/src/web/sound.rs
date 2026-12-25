use std::path::Path;
use std::sync::Arc;

use crate::audio::{AudioBuffer, AudioReader};
use crate::MediaError;

fn sound_at(path: &Path, stream: u32, rate: u32) -> Result<Arc<[f32]>, MediaError> {
    super::sound_at(path, stream, rate).ok_or(MediaError::NoStreams)
}

pub(crate) fn decode_all(path: &Path, target_rate: u32) -> Result<AudioBuffer, MediaError> {
    Ok(AudioBuffer {
        rate: target_rate,
        samples: sound_at(path, 0, target_rate)?.to_vec(),
    })
}

/// One reader of a file's sound. It is all in memory, so every frame of it
/// is as near as any other.
pub(crate) struct Sound {
    samples: Arc<[f32]>,
    next: u64,
}

impl Sound {
    fn frames(&self) -> u64 {
        (self.samples.len() / 2) as u64
    }
}

impl AudioReader {
    pub fn open(path: &Path, target_rate: u32) -> Result<Self, MediaError> {
        Self::open_stream(path, 0, target_rate)
    }

    pub fn open_stream(path: &Path, stream: u32, target_rate: u32) -> Result<Self, MediaError> {
        Ok(Self(Sound {
            samples: sound_at(path, stream, target_rate)?,
            next: 0,
        }))
    }

    #[must_use]
    pub fn lands(&self) -> bool {
        true
    }

    #[must_use]
    pub fn position(&self) -> u64 {
        self.0.next
    }

    #[must_use]
    pub fn reaches(&self, _start: u64, _exact: bool) -> Option<u64> {
        Some(0)
    }

    #[must_use]
    pub fn total(&self) -> Option<u64> {
        Some(self.0.frames())
    }

    pub fn set_total(&mut self, _total: u64) {}

    pub fn read(
        &mut self,
        start: u64,
        frames: usize,
        _exact: bool,
    ) -> Result<(Vec<f32>, bool), MediaError> {
        let start = start.min(self.0.frames());
        let end = start.saturating_add(frames as u64).min(self.0.frames());
        let out = self
            .0
            .samples
            .get(start as usize * 2..end as usize * 2)
            .unwrap_or_default()
            .to_vec();
        self.0.next = end;
        Ok((out, true))
    }

    pub fn length(&mut self) -> Result<u64, MediaError> {
        Ok(self.0.frames())
    }
}
