use std::path::Path;

use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen::JsValue;

use crate::audio::resample::Resampler;
use crate::audio::{AudioBuffer, AudioReader};
use crate::MediaError;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(catch, js_namespace = lumitMedia, js_name = sound)]
    fn page_sound(path: &str, stream: u32, first: f64, out: &mut [f32]) -> Result<(), JsValue>;
}

pub(crate) fn decode_all(path: &Path, target_rate: u32) -> Result<AudioBuffer, MediaError> {
    let sound = Sound::open(path, 0, target_rate)?;
    Ok(AudioBuffer {
        rate: target_rate,
        samples: sound.part(0, sound.frames()),
    })
}

/// One reader of a file's sound. The page holds all of it, so every frame of
/// it is as near as any other.
pub(crate) struct Sound {
    path: String,
    stream: u32,
    held: u64,
    resampler: Option<Resampler>,
}

impl Sound {
    fn open(path: &Path, stream: u32, rate: u32) -> Result<Self, MediaError> {
        let (from, held) = super::sound(path, stream).ok_or(MediaError::NoStreams)?;
        Ok(Self {
            path: path.to_string_lossy().into_owned(),
            stream,
            held,
            resampler: (from != rate).then(|| Resampler::new(from, rate)).flatten(),
        })
    }

    fn frames(&self) -> u64 {
        self.resampler
            .as_ref()
            .map_or(self.held, |resampler| resampler.made_of(self.held))
    }

    fn part(&self, start: u64, count: u64) -> Vec<f32> {
        let read = |first: u64, end: u64| {
            let mut out = vec![0.0; end.saturating_sub(first) as usize * 2];
            let _ = page_sound(&self.path, self.stream, first as f64, &mut out);
            out
        };
        match &self.resampler {
            Some(resampler) => resampler.part(self.held, start, count, read),
            None => {
                let start = start.min(self.held);
                read(start, start.saturating_add(count).min(self.held))
            }
        }
    }
}

impl AudioReader {
    pub fn open(path: &Path, target_rate: u32) -> Result<Self, MediaError> {
        Self::open_stream(path, 0, target_rate)
    }

    pub fn open_stream(path: &Path, stream: u32, target_rate: u32) -> Result<Self, MediaError> {
        Sound::open(path, stream, target_rate).map(Self)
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
        Ok((self.0.part(start, frames as u64), true))
    }

    pub fn length(&mut self) -> Result<u64, MediaError> {
        Ok(self.0.frames())
    }
}
