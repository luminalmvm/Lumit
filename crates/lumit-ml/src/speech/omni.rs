use super::{boundaries, runtime, timing::Boundary, MlError};
use crate::session::{Feed, Place, Session};
use std::{collections::BTreeMap, path::Path};
use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

#[derive(Debug)]
pub(super) struct Model {
    pub device: runtime::Device,
    net: Session,
    vocab: BTreeMap<String, i64>,
}

impl Model {
    pub(super) fn open(path: &Path, device: runtime::Device) -> Result<Self, MlError> {
        let vocab = std::fs::read(path.join("vocab.json")).map_err(|_| MlError::PackUnreadable)?;
        let vocab: BTreeMap<String, i64> =
            serde_json::from_slice(&vocab).map_err(|_| MlError::PackUnreadable)?;
        if vocab.get(" ") != Some(&4) {
            return Err(MlError::PackUnreadable);
        }
        Ok(Self {
            device,
            net: Session::on_device(path, "alignment.onnx", device)?,
            vocab,
        })
    }
    pub(super) fn align(
        &mut self,
        audio: &[f32],
        words: &[&str],
    ) -> Result<Vec<Boundary>, MlError> {
        let mut symbols = vec![0, 4];
        let mut tokens = Vec::new();
        for word in words {
            if !tokens.is_empty() {
                tokens.push((String::new(), vec![1]));
            }
            let mut ids = Vec::new();
            for c in word.nfkc().flat_map(char::to_lowercase) {
                let c = match c {
                    'ي' => 'ی',
                    'ك' => 'ک',
                    other => other,
                };
                if is_combining_mark(c) || !c.is_alphanumeric() {
                    continue;
                }
                let symbol = *self
                    .vocab
                    .get(&c.to_string())
                    .ok_or(MlError::ShapeMismatch)?;
                if symbol < 5 {
                    return Err(MlError::ShapeMismatch);
                }
                let index = symbols
                    .iter()
                    .position(|v| *v == symbol)
                    .unwrap_or_else(|| {
                        symbols.push(symbol);
                        symbols.len() - 1
                    });
                ids.push(index);
            }
            if ids.is_empty() {
                return Err(MlError::ShapeMismatch);
            }
            tokens.push((String::new(), ids));
        }
        let mean = audio.iter().sum::<f32>() / audio.len() as f32;
        let var = audio.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / audio.len() as f32;
        let scale = (var + 1e-7).sqrt().recip();
        let data = audio
            .iter()
            .map(|&v| (v - mean) * scale)
            .collect::<Vec<_>>();
        let mut out = self.net.bound(
            &[
                ("samples", Feed::F32(&[1, data.len()], &data)),
                ("symbols", Feed::I64(&[symbols.len()], &symbols)),
            ],
            &[("scores", Place::Host)],
        )?;
        let result = out.pop().ok_or(MlError::ShapeMismatch)?;
        let (shape, p) = result.read()?;
        if shape.len() != 2 || shape[1] != symbols.len() {
            return Err(MlError::ShapeMismatch);
        }
        let spans = boundaries::locate(p, symbols.len(), 0, &tokens, 2, None, audio.len())
            .ok_or(MlError::ShapeMismatch)?;
        let mut result = spans
            .iter()
            .step_by(2)
            .map(|w| Boundary {
                start: (w.start * 16000.).round() as usize + 40,
                end: ((w.end * 16000.).round() as usize + 40).min(audio.len()),
                confidence: w.probability,
                wildcard: false,
            })
            .collect::<Vec<_>>();
        extend(audio, &mut result);
        Ok(result)
    }
}

fn extend(audio: &[f32], words: &mut [Boundary]) {
    let db = audio
        .chunks_exact(80)
        .map(|chunk| 10. * (1e-12 + chunk.iter().map(|x| x * x).sum::<f32>() / 80.).log10())
        .collect::<Vec<_>>();
    if db.is_empty() {
        return;
    }
    let mut sorted = db.clone();
    sorted.sort_unstable_by(f32::total_cmp);
    let floor = sorted[sorted.len() / 10];
    let peak = sorted[sorted.len() * 95 / 100];
    let threshold = (floor + 12.).clamp(peak - 22., peak - 12.);
    for i in 0..words.len() {
        let limit = words.get(i + 1).map_or(audio.len(), |b| b.start);
        let end = words[i].end;
        let quiet = (end / 80..=limit.min(end + 4000) / 80).find(|j| {
            db.get(*j..*j + 12)
                .is_some_and(|s| s.iter().filter(|v| **v < threshold).count() >= 11)
        });
        words[i].end = quiet.map_or(end + 800, |j| j * 80).min(limit).max(end);
    }
}
