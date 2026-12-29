mod ultra;
use super::{
    mel::{Mel, FRAMES, WINDOW},
    recogniser::halfway,
    runtime,
    tokens::Tokens,
    Arch, MlError,
};
use crate::session::{Feed, Held, Place, Session};
use std::{collections::BTreeMap, path::Path};

#[derive(Debug, serde::Deserialize)]
struct Prompt {
    prefix: Vec<i64>,
    suffix: Vec<i64>,
    #[serde(default)]
    stop: Vec<i64>,
    #[serde(default)]
    stamp: Option<i64>,
    #[serde(default)]
    language: BTreeMap<String, Vec<i64>>,
}

#[derive(Debug)]
pub(super) struct Model {
    pub device: runtime::Device,
    encoder: Session,
    decoder: Session,
    boundary: Option<Session>,
    prompt: Prompt,
    tokens: Tokens,
    width: usize,
    mel: Mel,
}

impl Model {
    pub(super) fn open(path: &Path, device: runtime::Device, arch: &Arch) -> Result<Self, MlError> {
        let contents = std::fs::read_to_string(path.join("pieces.json"))
            .map_err(|_| MlError::PackUnreadable)?;
        let prompt: Prompt =
            serde_json::from_str(&contents).map_err(|_| MlError::PackUnreadable)?;
        if prompt.stamp.is_some() != matches!(arch, Arch::QwenAlign)
            || prompt.prefix.is_empty()
            || prompt.suffix.is_empty()
        {
            return Err(MlError::PackUnreadable);
        }
        let load = |name| Session::on_device(path, name, device);
        Ok(Self {
            device,
            encoder: load("encoder.onnx")?,
            decoder: if prompt.stamp.is_none() {
                Session::growing_decoder(path, "decoder.onnx", device)?
            } else {
                load("decoder.onnx")?
            },
            boundary: prompt.stamp.map(|_| load("boundary.onnx")).transpose()?,
            tokens: Tokens::parse(&contents)?,
            prompt,
            width: if matches!(arch, Arch::QwenLarge) {
                2048
            } else {
                1024
            },
            mel: Mel::new(128),
        })
    }

    fn encode(&mut self, audio: &[f32]) -> Result<(Held, usize), MlError> {
        if !(480..=WINDOW).contains(&audio.len()) {
            return Err(MlError::ShapeMismatch);
        }
        let n = audio.len() / 160;
        let blocks = n.div_ceil(100);
        let mut mel = vec![0.; blocks * 128 * 100];
        for (band, row) in self.mel.log_mel(audio).chunks_exact(FRAMES).enumerate() {
            for (i, col) in row[..n].chunks(100).enumerate() {
                let at = (i * 128 + band) * 100;
                mel[at..at + col.len()].copy_from_slice(col);
            }
        }
        let frames = n / 100 * 13 + (n % 100).div_ceil(8);
        let indices: Vec<_> = (0..frames as i64).collect();
        let mask: Vec<_> = (0..frames * frames)
            .map(|p| {
                if p / frames / 104 == p % frames / 104 {
                    0.
                } else {
                    -10000.
                }
            })
            .collect();
        let mut outputs = self.encoder.bound(
            &[
                ("mel", Feed::F32(&[blocks, 1, 128, 100], &mel)),
                ("positions", Feed::I64(&[frames], &indices)),
                ("mask", Feed::F32(&[frames, frames], &mask)),
            ],
            &[("encoded", Place::Device)],
        )?;
        Ok((outputs.pop().ok_or(MlError::ShapeMismatch)?, frames))
    }

    fn decode(
        &mut self,
        prefix: &[i64],
        audio: Option<(&Held, usize)>,
        suffix: &[i64],
        history: Option<(&Held, usize)>,
        slots: &[i64],
    ) -> Result<(Held, Held, usize), MlError> {
        let before = history.map_or(0, |h| h.1);
        let steps = prefix.len() + audio.map_or(0, |a| a.1) + suffix.len();
        let total = steps + before;
        if steps == 0 || total > 2048 {
            return Err(MlError::ShapeMismatch);
        }
        let mut cos = Vec::with_capacity(steps * 128);
        let mut sin = Vec::with_capacity(steps * 128);
        let mut mask = vec![0.; steps * total];
        for (i, row) in mask.chunks_exact_mut(total).enumerate() {
            let at = i + before;
            row[at + 1..].fill(-10000.);
            for j in 0..128 {
                let angle = at as f64 * 1e6_f64.powf(-f64::from(j % 64) / 64.);
                let (s, c) = (angle as f32).sin_cos();
                cos.push(c);
                sin.push(s);
            }
        }
        let size = [steps, 128];
        let none = [0, self.width];
        let pre = [prefix.len()];
        let post = [suffix.len()];
        let span = [steps, total];
        let count = [slots.len()];
        let mut feeds = vec![
            ("prefix", Feed::I64(&pre, prefix)),
            (
                "audio",
                audio.map_or(Feed::F32(&none, &[]), |(a, _)| Feed::Held(a)),
            ),
            ("suffix", Feed::I64(&post, suffix)),
            ("cos", Feed::F32(&size, &cos)),
            ("sin", Feed::F32(&size, &sin)),
            ("mask", Feed::F32(&span, &mask)),
            ("read", Feed::I64(&count, slots)),
        ];
        let outputs = if self.prompt.stamp.is_some() {
            [("scores", Place::Host), ("hidden", Place::Device)]
        } else {
            feeds.push((
                "past",
                history.map_or(Feed::F32(&[56, 8, 0, 128], &[]), |(a, _)| Feed::Held(a)),
            ));
            [("token", Place::Host), ("next", Place::Device)]
        };
        let mut out = self.decoder.bound(&feeds, &outputs)?.into_iter();
        Ok((
            out.next().ok_or(MlError::ShapeMismatch)?,
            out.next().ok_or(MlError::ShapeMismatch)?,
            total,
        ))
    }

    pub(super) fn recognise(
        &mut self,
        audio: &[f32],
        language: &str,
        cancel: Option<&std::sync::atomic::AtomicBool>,
    ) -> Result<Vec<String>, MlError> {
        if let Some(words) = self.written(audio, language, cancel)? {
            return Ok(words);
        }
        let Some(at) = halfway(audio) else {
            return Ok(Vec::new());
        };
        let mut words = self.recognise(&audio[..at], language, cancel)?;
        words.extend(self.recognise(&audio[at..], language, cancel)?);
        Ok(words)
    }

    /// The words of `audio`, or `None` when the model never got to the end.
    fn written(
        &mut self,
        audio: &[f32],
        language: &str,
        cancel: Option<&std::sync::atomic::AtomicBool>,
    ) -> Result<Option<Vec<String>>, MlError> {
        let mut prefix = self.prompt.prefix.clone();
        let mut suffix = self.prompt.suffix.clone();
        suffix.extend(
            self.prompt
                .language
                .get(language)
                .ok_or(MlError::PackUnreadable)?,
        );
        if audio.iter().all(|v| v.abs() < 1e-6) {
            return Ok(Some(vec![]));
        }
        let (encoded, frames) = self.encode(audio)?;
        let mut state = None;
        let mut tokens = Vec::new();
        let mut slot = prefix.len() + suffix.len() + frames - 1;
        loop {
            if cancel.is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Relaxed)) {
                return Err(MlError::Cancelled);
            }
            let frame = state.is_none().then_some((&encoded, frames));
            let (output, next, len) = self.decode(
                &prefix,
                frame,
                &suffix,
                state.as_ref().map(|(h, n)| (h, *n)),
                &[slot as i64],
            )?;
            let value = output
                .read()?
                .1
                .first()
                .copied()
                .ok_or(MlError::ShapeMismatch)?;
            if !value.is_finite() || !(0.0..152064.).contains(&value) {
                return Err(MlError::ShapeMismatch);
            }
            let token = value as i64;
            if self.prompt.stop.contains(&token) {
                break;
            }
            if tokens.len() >= 512 || token >= 151643 {
                return Ok(None);
            }
            tokens.push(token as u32);
            state = Some((next, len));
            prefix.clear();
            prefix.push(token);
            suffix.clear();
            slot = 0;
        }
        let bytes = self.tokens.bytes(&tokens, 151643);
        Ok(Some(split(&String::from_utf8_lossy(&bytes), language)))
    }
}

fn split(text: &str, language: &str) -> Vec<String> {
    let mut result: Vec<String> = Vec::new();
    let mut pending = String::new();
    let mut word = |piece: &str| {
        let piece = piece.trim();
        if piece.is_empty() {
            return;
        }
        if piece.chars().any(char::is_alphanumeric) {
            let mut item = std::mem::take(&mut pending);
            item.push_str(piece);
            result.push(item);
        } else if let Some(last) = result.last_mut() {
            last.push_str(piece)
        } else {
            pending.push_str(piece)
        }
    };
    match language {
        "th" => {
            let segmenter = icu_segmenter::WordSegmenter::new_dictionary(Default::default());
            let mut start = 0;
            for end in segmenter.segment_str(text) {
                word(&text[start..end]);
                start = end;
            }
        }
        "zh" | "yue" | "ja" => {
            let mut from = 0;
            for (i, c) in text.char_indices() {
                let single = matches!(c,'\u{3040}'..='\u{30ff}'|'\u{3400}'..='\u{9fff}'|'\u{20000}'..='\u{3134f}');
                if single || c.is_whitespace() {
                    word(&text[from..i]);
                    from = i + c.len_utf8();
                    if single {
                        word(&text[i..from])
                    }
                }
            }
            word(&text[from..])
        }
        _ => text.split_whitespace().for_each(word),
    }
    result
}
