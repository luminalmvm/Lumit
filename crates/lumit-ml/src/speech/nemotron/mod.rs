mod features;
mod fusion;
mod heads;
mod path;
pub(super) mod timing;

use super::{runtime, Arch, MlError};
use crate::session::{Feed, Place, Session};
use features::Filters;
use path::Tokens;
use sentencepiece_rs::SentencePieceProcessor;
use std::path::Path;

pub(crate) const FILES: &[&str] = &[
    "enc0.onnx",
    "enc5.onnx",
    "enc10.onnx",
    "enc15.onnx",
    "enc20.onnx",
    "enc25.onnx",
    "enc30.onnx",
    "ctc.onnx",
    "start.onnx",
    "end.onnx",
    "dense.onnx",
    "startfusion.onnx",
    "endfusion.onnx",
    "features.bin",
    "tokenizer.model",
];

#[derive(Debug)]
pub(super) struct Model {
    sp: SentencePieceProcessor,
    filters: Filters,
    encoder: Vec<Session>,
    ctc: Session,
    start: Session,
    end: Session,
    dense: Session,
    start_fusion: Session,
    end_fusion: Session,
    device: runtime::Device,
    path: std::path::PathBuf,
}

struct Boundary {
    start: usize,
    end: usize,
    confidence: f32,
    wildcard: bool,
}

impl Model {
    fn open(path: &Path, cpu: bool) -> Result<Self, MlError> {
        let sp = SentencePieceProcessor::open(path.join("tokenizer.model"))
            .map_err(|_| MlError::PackUnreadable)?;
        if sp.unk_id() != 0 || sp.model().vocab_size() != 23862 || sp.piece_to_id("▁") == 0 {
            return Err(MlError::PackUnreadable);
        }
        let filters = Filters::load(path)?;
        let head = |name| Session::open_on_cpu(path, name, 2);
        let open = |device| {
            let encoder = FILES
                .iter()
                .take_while(|f| f.starts_with("enc"))
                .map(|f| Session::on_device(path, f, device))
                .collect::<Result<Vec<_>, _>>()?;
            Ok((
                encoder,
                Session::on_device(path, "ctc.onnx", device)?,
                device,
            ))
        };
        let (encoder, ctc, device) = if cpu {
            open(runtime::Device::Cpu)?
        } else {
            runtime::select(Some(&Arch::Nemotron), open)?
        };
        Ok(Self {
            sp,
            filters,
            encoder,
            ctc,
            device,
            path: path.to_owned(),
            start: head("start.onnx")?,
            end: head("end.onnx")?,
            dense: head("dense.onnx")?,
            start_fusion: head("startfusion.onnx")?,
            end_fusion: head("endfusion.onnx")?,
        })
    }

    fn align(&mut self, audio: &[f32], words: &[&str]) -> Result<Vec<Boundary>, MlError> {
        if !(800..=480000).contains(&audio.len())
            || words.is_empty()
            || words.len() > 256
            || !audio.iter().all(|v| v.is_finite())
        {
            return Err(MlError::ShapeMismatch);
        }
        let tokens = Tokens::new(&self.sp, words)?;
        let features = self.filters.analyse(audio)?;
        let mut state = None;
        for session in &mut self.encoder {
            let shape = [1, 128, features.frames];
            let feed = state
                .as_ref()
                .map_or(Feed::F32(&shape, &features.mel), Feed::Held);
            state = session
                .bound(&[("x0", feed)], &[("out", Place::Device)])?
                .pop();
        }
        let vocab = &tokens.vocabulary;
        let output = self.ctc.bound(
            &[
                (
                    "x0",
                    Feed::Held(state.as_ref().ok_or(MlError::ShapeMismatch)?),
                ),
                ("x1", Feed::I64(&[vocab.len()], vocab)),
            ],
            &[("scores", Place::Host), ("hidden", Place::Host)],
        )?;
        let [a, b] = output.as_slice() else {
            return Err(MlError::ShapeMismatch);
        };
        let (shape, lp) = a.read()?;
        let (dims, hidden) = b.read()?;
        let frames = features.frames / 4;
        if shape != [frames, vocab.len()]
            || dims != [frames, 1280]
            || !lp.iter().chain(hidden).all(|x| x.is_finite())
        {
            return Err(MlError::ShapeMismatch);
        }
        let signal = heads::Audio {
            features: &features,
            filters: &self.filters,
            tokens: &tokens,
            scores: lp,
            hidden: hidden
                .iter()
                .map(|&v| half::bf16::from_f32(v).to_f32())
                .collect(),
        };
        let mut path = tokens.trace(lp, None)?;
        let mut pools = signal.pools(&path);
        let mut raw = signal.raw(&path);
        let dense = signal.dense(&mut self.dense, &pools)?;
        let mut start = signal.start(&mut self.start, &path, &pools, &raw)?;
        let bonus = dense.bonus(frames, &raw, &start);
        let refined = tokens.trace(lp, Some(&bonus))?;
        if refined != path {
            path = refined;
            pools = signal.pools(&path);
            raw = signal.raw(&path);
            start = signal.start(&mut self.start, &path, &pools, &raw)?;
        }
        let duration = audio.len() as f32 / 16.;
        let starts = fusion::fuse(&mut self.start_fusion, &dense, &raw, start, duration, None)?;
        let fixed = fusion::project(&starts, &raw, duration);
        let end = signal.end(&mut self.end, &pools, &raw, &fixed)?;
        let ends = fusion::fuse(
            &mut self.end_fusion,
            &dense,
            &raw,
            end,
            duration,
            Some(&fixed),
        )?;
        let mut cursor = 0;
        tokens
            .spans
            .iter()
            .enumerate()
            .map(|(i, w)| {
                let start = (fixed[i][0] * 16.).round() as usize;
                let end = (ends[i] * 16.).round() as usize;
                if start < cursor || start >= end || end > audio.len() {
                    return Err(MlError::ShapeMismatch);
                }
                cursor = end;
                let confidence = (w.first..=w.last)
                    .map(|k| {
                        let label = tokens.ids[k];
                        path[k]
                            .clone()
                            .map(|t| {
                                let row = &lp[t * vocab.len()..];
                                if label == 0 {
                                    row[0]
                                } else {
                                    row[label] - row[0]
                                }
                            })
                            .fold(f32::NEG_INFINITY, f32::max)
                    })
                    .sum::<f32>()
                    / (w.last + 1 - w.first) as f32;
                Ok(Boundary {
                    start,
                    end,
                    confidence: confidence.min(0.).exp(),
                    wildcard: w.wildcard,
                })
            })
            .collect()
    }
}
