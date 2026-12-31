use std::path::Path;

use super::fbank::{Fbank, BANDS};
use crate::{
    error::MlError,
    session::{Feed, Place, Prefer, Session},
};

#[derive(Debug)]
pub struct Voices {
    session: Session,
    fbank: Fbank,
}

impl Voices {
    pub fn open(dir: &Path) -> Result<Self, MlError> {
        Ok(Self {
            session: Session::open(dir, "eres2net.onnx", Prefer::Cpu)?,
            fbank: Fbank::new(),
        })
    }
    /// The fingerprints of some stretches of speech at 16 kHz, each of
    /// length one, in order. Stretches of the same length go through the
    /// model together.
    ///
    /// # Errors
    ///
    /// Whatever a run refuses.
    pub fn fingerprints(&mut self, stretches: &[&[f32]]) -> Result<Vec<Vec<f32>>, MlError> {
        let features: Vec<(Vec<f32>, usize)> =
            stretches.iter().map(|s| self.fbank.fbank(s)).collect();
        let mut out = vec![Vec::new(); stretches.len()];
        let mut lengths: Vec<usize> = features.iter().map(|(_, frames)| *frames).collect();
        lengths.sort_unstable();
        lengths.dedup();
        for frames in lengths.into_iter().filter(|frames| *frames > 0) {
            let members: Vec<usize> = (0..features.len())
                .filter(|at| features[*at].1 == frames)
                .collect();
            let batch: Vec<f32> = members
                .iter()
                .flat_map(|at| features[*at].0.iter().copied())
                .collect();
            let ran = self.session.bound(
                &[("x", Feed::F32(&[members.len(), frames, BANDS], &batch))],
                &[("embedding", Place::Host)],
            )?;
            let (shape, prints) = ran.first().ok_or(MlError::ShapeMismatch)?.read()?;
            let width = shape.last().copied().unwrap_or(0);
            for (row, at) in members.iter().enumerate() {
                let print = prints
                    .get(row * width..(row + 1) * width)
                    .ok_or(MlError::ShapeMismatch)?;
                out[*at] = unit(print.to_vec());
            }
        }
        Ok(out)
    }
}

/// `vector` scaled to length one, or left alone when it has no length.
#[must_use]
pub fn unit(mut vector: Vec<f32>) -> Vec<f32> {
    let length = vector.iter().map(|v| v * v).sum::<f32>().sqrt();
    if length > 0.0 {
        for value in &mut vector {
            *value /= length;
        }
    }
    vector
}
