use super::{
    align::Timed,
    mel::RATE,
    recogniser::{best, characters},
};
use crate::{
    error::MlError,
    session::{Feed, Held, Place, Session},
};
use std::path::Path;

pub(super) const LANGUAGES: &[&str] = &[
    "bg", "hr", "cs", "da", "nl", "en", "et", "fi", "fr", "de", "el", "hu", "it", "lv", "lt", "mt",
    "pl", "pt", "ro", "ru", "sk", "sl", "es", "sv", "uk",
];
const CHANNELS: usize = 1024;
const STEP: usize = 1280;
const BLANK: usize = 8192;

#[derive(Debug)]
pub(super) struct Parakeet {
    features: Session,
    encoder: Session,
    decoder: Session,
    tokens: Vec<String>,
}

impl Parakeet {
    pub(super) fn open(path: &Path) -> Result<Self, MlError> {
        let mut tokens = vec![String::new(); BLANK + 1];
        for (text, id) in characters(&path.join("vocab.txt"))? {
            *tokens.get_mut(id).ok_or(MlError::PackUnreadable)? = text;
        }
        if tokens.last().is_none_or(|t| t != "<blk>") {
            return Err(MlError::PackUnreadable);
        }
        Ok(Self {
            features: Session::open_on_cpu(path, "nemo128.onnx", 2)?,
            encoder: Session::speech_model(|provider| {
                Session::on_device(path, "encoder-model.int8.onnx", provider)
            })?,
            decoder: Session::open_on_cpu(path, "decoder_joint-model.int8.onnx", 1)?,
            tokens,
        })
    }

    pub(super) fn provider(&self) -> &'static str {
        self.encoder.provider()
    }

    pub(super) fn recognise(&mut self, audio: &[f32]) -> Result<Vec<Timed>, MlError> {
        let features = self.features.bound(
            &[
                ("waveforms", Feed::F32(&[1, audio.len()], audio)),
                ("waveforms_lens", Feed::I64(&[1], &[audio.len() as i64])),
            ],
            &[("features", Place::Host), ("features_lens", Place::Host)],
        )?;
        let [signal, len] = features.as_slice() else {
            return Err(MlError::ShapeMismatch);
        };
        let out = self.encoder.bound(
            &[
                ("audio_signal", Feed::Held(signal)),
                ("length", Feed::Held(len)),
            ],
            &[("outputs", Place::Host), ("encoded_lengths", Place::Host)],
        )?;
        let [encoded, len] = out.as_slice() else {
            return Err(MlError::ShapeMismatch);
        };
        let (dims, frames) = encoded.read()?;
        let [1, CHANNELS, stride] = dims.as_slice() else {
            return Err(MlError::ShapeMismatch);
        };
        let steps = len.length()?.min(*stride);
        let zeros = [0.; 1280];
        let mut state: Option<(Held, Held)> = None;
        let mut token = BLANK;
        let mut input = [0.; CHANNELS];
        let mut words = Vec::new();
        let mut word = Word::default();
        let (mut t, mut run) = (0, 0);
        while t < steps {
            for (dst, channel) in input.iter_mut().zip(frames.chunks_exact(*stride)) {
                *dst = channel[t];
            }
            let initial = || Feed::F32(&[2, 1, 640], &zeros);
            let mut out = self
                .decoder
                .bound(
                    &[
                        ("encoder_outputs", Feed::F32(&[1, CHANNELS, 1], &input)),
                        ("targets", Feed::I32(&[1, 1], &[token as i32])),
                        ("target_length", Feed::I32(&[1], &[1])),
                        (
                            "input_states_1",
                            state.as_ref().map_or_else(initial, |s| Feed::Held(&s.0)),
                        ),
                        (
                            "input_states_2",
                            state.as_ref().map_or_else(initial, |s| Feed::Held(&s.1)),
                        ),
                    ],
                    &[
                        ("outputs", Place::Host),
                        ("output_states_1", Place::Host),
                        ("output_states_2", Place::Host),
                    ],
                )?
                .into_iter();
            let result = out.next().ok_or(MlError::ShapeMismatch)?;
            let (_, scores) = result.read()?;
            if scores.len() != BLANK + 6 {
                return Err(MlError::ShapeMismatch);
            }
            let (labels, durations) = scores.split_at(BLANK + 1);
            let id = best(labels)?;
            let duration = best(durations)?;
            if id != BLANK {
                let piece = &self.tokens[id];
                if piece.starts_with('▁') {
                    word.finish(&mut words, audio.len());
                }
                if !piece.starts_with('<') {
                    let prob = 1.
                        / labels
                            .iter()
                            .map(|score| (score - labels[id]).exp())
                            .sum::<f32>();
                    word.push(piece, t, duration, prob);
                }
                token = id;
                state = Some((
                    out.next().ok_or(MlError::ShapeMismatch)?,
                    out.next().ok_or(MlError::ShapeMismatch)?,
                ));
                run += 1;
            }
            if duration > 0 || id == BLANK || run >= 10 {
                t += duration.max(1);
                run = 0;
            }
        }
        word.finish(&mut words, audio.len());
        Ok(words)
    }
}

#[derive(Default)]
struct Word {
    text: String,
    start: Option<usize>,
    end: usize,
    confidence: f32,
    count: usize,
}

impl Word {
    fn push(&mut self, piece: &str, t: usize, duration: usize, prob: f32) {
        self.text.push_str(piece.trim_start_matches('▁'));
        if piece.chars().any(char::is_alphanumeric) {
            self.start.get_or_insert(t * STEP);
            self.end = (t + duration) * STEP;
            self.confidence += prob;
            self.count += 1;
        }
    }

    fn finish(&mut self, words: &mut Vec<Timed>, samples: usize) {
        let word = std::mem::take(self);
        let Some(start) = word.start else {
            if let Some(last) = words.last_mut() {
                last.text.push_str(&word.text)
            }
            return;
        };
        let start = start.min(samples.saturating_sub(1));
        let end = word.end.max(start + 1).min(samples);
        words.push(Timed {
            text: word.text,
            start: start as f64 / RATE as f64,
            end: end as f64 / RATE as f64,
            probability: word.confidence / word.count as f32,
        });
    }
}
