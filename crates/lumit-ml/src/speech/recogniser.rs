use super::{
    align::Timed,
    boundaries, features,
    mel::{HOP, RATE},
};
use crate::{
    error::MlError,
    manifest::CohereWeights,
    session::{Feed, Held, Place, Session},
};
use std::{collections::BTreeMap, path::Path};

pub(super) const LANGUAGES: [&str; 14] = [
    "ar", "de", "el", "en", "es", "fr", "it", "ja", "ko", "nl", "pl", "pt", "vi", "zh",
];

#[derive(Debug)]
pub(super) struct Recogniser {
    encoder: Session,
    pub(super) detector: Option<Session>,
    decoder: Option<Session>,
    pieces: Vec<String>,
    targets: BTreeMap<String, usize>,
    merges: BTreeMap<(String, String), usize>,
    cache: Vec<(String, String, usize)>,
}

#[derive(serde::Deserialize)]
struct Tokens {
    model: Vocabulary,
}
#[derive(serde::Deserialize)]
struct Vocabulary {
    vocab: BTreeMap<String, usize>,
    merges: Vec<(String, String)>,
}

fn vocabulary(path: &Path) -> Result<Vocabulary, MlError> {
    let file = std::fs::File::open(path).map_err(|_| MlError::PackUnreadable)?;
    if file.metadata().map_or(true, |m| m.len() > 8 * 1024 * 1024) {
        return Err(MlError::PackUnreadable);
    }
    let tokens: Tokens = serde_json::from_reader(std::io::BufReader::new(file))
        .map_err(|_| MlError::PackUnreadable)?;
    Ok(tokens.model)
}

pub(super) fn characters(path: &Path) -> Result<BTreeMap<String, usize>, MlError> {
    let s = std::fs::read_to_string(path).map_err(|_| MlError::PackUnreadable)?;
    s.lines()
        .map(|line| {
            let (piece, id) = line.rsplit_once(' ').ok_or(MlError::PackUnreadable)?;
            Ok((
                piece.to_owned(),
                id.parse().map_err(|_| MlError::PackUnreadable)?,
            ))
        })
        .collect()
}

impl Recogniser {
    pub(super) fn open(path: &Path, weights: Option<CohereWeights>) -> Result<Self, MlError> {
        let giga = weights.is_none();
        let (encoder, decoder) = Session::speech_model(|provider| {
            if let Some(weights) = weights {
                let [encoder, decoder] = weights.graphs();
                Ok((
                    Session::on_device(path, encoder, provider)?,
                    Some(Session::on_device(path, decoder, provider)?),
                ))
            } else {
                Ok((
                    Session::on_device(path, "v4_ctc.fp16.onnx", provider)?,
                    None,
                ))
            }
        })?;
        let detector = giga
            .then(|| Session::open_on_cpu(path, "vad.onnx", 2))
            .transpose()?;
        let (words, targets, merges) = if giga {
            (
                characters(&path.join("v4_ctc_e2e_vocab.txt"))?,
                characters(&path.join("v4_ctc_vocab.txt"))?,
                BTreeMap::new(),
            )
        } else {
            let vocab = vocabulary(&path.join("alignment_tokenizer.json"))?;
            (
                vocabulary(&path.join("tokenizer.json"))?.vocab,
                vocab.vocab,
                vocab
                    .merges
                    .into_iter()
                    .enumerate()
                    .map(|(i, k)| (k, i))
                    .collect(),
            )
        };
        let mut pieces = vec![String::new(); words.len()];
        for (text, id) in words {
            *pieces.get_mut(id).ok_or(MlError::PackUnreadable)? = text;
        }
        let cache = decoder
            .as_ref()
            .map(|s| {
                s.inputs()
                    .into_iter()
                    .filter_map(|(name, dims)| {
                        let suffix = name.strip_prefix("past_key_values.")?;
                        let heads = usize::try_from(*dims.get(1)?).ok()?;
                        Some((name.clone(), format!("present.{suffix}"), heads))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(Self {
            encoder,
            detector,
            decoder,
            pieces,
            targets,
            merges,
            cache,
        })
    }

    fn labels(&self, text: &str) -> Option<Vec<usize>> {
        let mut units = vec!["▁".to_owned()];
        let folded;
        let text = if self.decoder.is_some() {
            folded = text.replace(['ß', 'ẞ'], "ss").replace('ς', "σ");
            &folded
        } else {
            text
        };
        for c in text.chars().flat_map(char::to_lowercase) {
            if c.is_alphanumeric()
                || (c == '\'' && self.decoder.is_none())
                || ('\u{300}'..='\u{36f}').contains(&c)
            {
                units.push(if self.decoder.is_none() && c == 'ё' {
                    "е".to_owned()
                } else {
                    c.to_string()
                });
            }
        }
        if units.len() > 128 {
            return None;
        }
        while !self.merges.is_empty() {
            let Some((i, _)) = units
                .windows(2)
                .enumerate()
                .filter_map(|(i, p)| {
                    self.merges
                        .get(&(p[0].clone(), p[1].clone()))
                        .map(|rank| (i, *rank))
                })
                .min_by_key(|(_, rank)| *rank)
            else {
                break;
            };
            let right = units.remove(i + 1);
            units[i].push_str(&right);
        }
        let mut ids = Vec::new();
        for unit in units {
            if self.decoder.is_some() && unit == "▁" {
                continue;
            }
            if let Some(id) = self.targets.get(&unit) {
                ids.push(*id)
            } else if self.decoder.is_some() {
                for byte in unit.bytes() {
                    ids.push(*self.targets.get(&format!("<0x{byte:02X}>"))?)
                }
            } else {
                return None;
            }
        }
        Some(ids)
    }

    fn decode(
        &mut self,
        hidden: &Held,
        lang: Option<&str>,
    ) -> Result<Option<Vec<String>>, MlError> {
        let decoder = self.decoder.as_mut().ok_or(MlError::PackUnreadable)?;
        let language = format!("<|{}|>", lang.unwrap_or("unklang"));
        let lang_id = self
            .pieces
            .iter()
            .position(|v| v == &language)
            .ok_or(MlError::PackUnreadable)?;
        let mut ids = vec![13764, 7, 4, 5, 221, lang_id as i64];
        let mut past: Vec<Held> = vec![];
        let outputs: Vec<_> = std::iter::once(("logits", Place::Host))
            .chain(
                self.cache
                    .iter()
                    .map(|(_, n, _)| (n.as_str(), Place::Device)),
            )
            .collect();
        let shapes: Vec<_> = self.cache.iter().map(|(_, _, n)| [1, *n, 0, 128]).collect();
        let mut content = Vec::new();
        let mut pieces = Vec::new();
        let mut finished = false;
        for _ in ids.len()..512 {
            let dims = [1, ids.len()];
            let mut feeds = vec![
                ("input_ids", Feed::I64(&dims, &ids)),
                ("encoder_hidden_states", Feed::Held(hidden)),
            ];
            for (i, (name, _, _)) in self.cache.iter().enumerate() {
                feeds.push((
                    name.as_str(),
                    past.get(i).map_or(Feed::F32(&shapes[i], &[]), Feed::Held),
                ));
            }
            let mut tensors = decoder.bound(&feeds, &outputs)?.into_iter();
            let logits = tensors.next().ok_or(MlError::ShapeMismatch)?;
            let (_, data) = logits.read()?;
            let last = data
                .rchunks_exact(self.pieces.len().max(1))
                .next()
                .ok_or(MlError::ShapeMismatch)?;
            let id = best(last)?;
            if id == 3 || id == 1 {
                finished = true;
                break;
            }
            if let Some(token) = self.pieces.get(id) {
                if let Some(byte) = token
                    .strip_prefix("<0x")
                    .and_then(|v| v.strip_suffix('>'))
                    .and_then(|v| u8::from_str_radix(v, 16).ok())
                {
                    content.push(byte)
                } else if id >= 255 {
                    if !content.is_empty() {
                        pieces.extend(
                            String::from_utf8_lossy(&content)
                                .chars()
                                .map(|c| c.to_string()),
                        );
                        content.clear();
                    }
                    pieces.push(token.replace('▁', " "));
                }
            }
            past = tensors.collect();
            ids = vec![id as i64];
        }
        if !finished {
            return Ok(None);
        }
        pieces.extend(
            String::from_utf8_lossy(&content)
                .chars()
                .map(|c| c.to_string()),
        );
        let text = pieces.concat();
        let letters = || text.chars().filter(|c| c.is_alphabetic());
        let unspaced=matches!(lang,Some("zh"|"ja")) || (lang.is_none() && 2*letters().filter(|c|matches!(*c as u32,0x3040..=0x30ff|0x31f0..=0x31ff|0x3400..=0x9fff|0xf900..=0xfaff|0xff66..=0xff9f|0x20000..=0x2fa1f)).count()>letters().count());
        Ok(Some(if unspaced {
            pieces
                .into_iter()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .collect()
        } else {
            text.split_whitespace().map(str::to_owned).collect()
        }))
    }

    fn encode(&mut self, audio: &[f32], correction: bool) -> Result<Vec<Held>, MlError> {
        let cohere = self.decoder.is_some();
        let (n, data) = features::extract(audio, cohere)?;
        if cohere {
            self.encoder.bound(
                &[("input_features", Feed::F32(&[1, n, 128], &data))],
                &[
                    ("last_hidden_state", Place::Device),
                    ("word_timestamp_logits", Place::Host),
                    ("word_boundary_logits", Place::Host),
                ],
            )
        } else {
            self.encoder.bound(
                &[
                    ("features", Feed::F32(&[1, 64, n], &data)),
                    ("feature_lengths", Feed::I64(&[1], &[n as i64])),
                ],
                if correction {
                    &[
                        ("e2e_log_probs", Place::Host),
                        ("raw_log_probs", Place::Host),
                    ]
                } else {
                    &[("e2e_log_probs", Place::Host)]
                },
            )
        }
    }

    pub(super) fn recognise(
        &mut self,
        audio: &[f32],
        language: Option<&str>,
        given: Option<&[String]>,
    ) -> Result<Vec<Timed>, MlError> {
        if !self.multilingual() {
            return self.transcribe_window(audio, language, given);
        }
        let Some(range) = audible_window(audio) else {
            return if given.is_some() {
                Err(MlError::ShapeMismatch)
            } else {
                Ok(Vec::new())
            };
        };
        let start = range.start;
        let audio = &audio[range];
        let mut words = self.transcribe_window(audio, language, given)?;
        if words.is_empty() && given.is_none() {
            words = self.retry_empty(audio, language)?;
        }
        let offset = start as f64 / RATE as f64;
        for word in &mut words {
            word.start += offset;
            word.end += offset;
        }
        Ok(words)
    }

    fn retry_empty(
        &mut self,
        audio: &[f32],
        language: Option<&str>,
    ) -> Result<Vec<Timed>, MlError> {
        let pad = (RATE / 2).min(features::MAX_SAMPLES.saturating_sub(audio.len())) / HOP * HOP;
        if pad == 0 {
            return Ok(Vec::new());
        }
        let mut padded = vec![0.; audio.len() + pad];
        padded[pad..].copy_from_slice(audio);
        let mut recovered = self.transcribe_window(&padded, language, None)?;
        let shift = pad as f64 / RATE as f64;
        let end = audio.len() as f64 / RATE as f64;
        recovered.retain_mut(|w| {
            w.start = (w.start - shift).max(0.);
            w.end = (w.end - shift).min(end);
            w.start < w.end
        });
        if recovered.iter().any(|w| w.probability >= 0.5) {
            return Ok(recovered);
        }
        Ok(Vec::new())
    }

    fn transcribe_window(
        &mut self,
        audio: &[f32],
        language: Option<&str>,
        given: Option<&[String]>,
    ) -> Result<Vec<Timed>, MlError> {
        let outputs = self.encode(audio, given.is_some())?;
        let hidden = outputs.first().ok_or(MlError::ShapeMismatch)?;
        let cohere = self.decoder.is_some();
        let mut groups = Vec::new();
        if let Some(text) = given {
            groups.extend_from_slice(text)
        } else if cohere {
            let Some(decoded) = self.decode(hidden, language)? else {
                drop(outputs);
                if audio.len() < 8 * RATE {
                    return Err(MlError::ModelFailed(
                        "speech decoder reached its token limit".into(),
                    ));
                }
                let mid = audio.len() / 2;
                let start = mid - 2 * RATE;
                let at = start + quietest(&audio[start..mid + 2 * RATE]);
                let mut words = self.recognise(&audio[..at], language, None)?;
                append(
                    &mut words,
                    at,
                    self.recognise(&audio[at..], language, None)?,
                );
                return Ok(words);
            };
            groups = decoded;
        } else {
            return super::giga::words(hidden.read()?.1, &self.pieces, audio.len());
        }
        if groups.is_empty() {
            return Ok(vec![]);
        }
        let (shape, scores) = outputs.get(1).ok_or(MlError::ShapeMismatch)?.read()?;
        let classes = shape.last().copied().ok_or(MlError::ShapeMismatch)?;
        let edges = outputs.get(2).map(|h| h.read().map(|v| v.1)).transpose()?;
        let edges = edges.map(|e| &e[..e.len().min(2 * (audio.len() / HOP))]);
        let mut targets: Vec<(String, Vec<usize>)> = Vec::new();
        let mut prefix = String::new();
        for text in &groups {
            let Some(mut labels) = self.labels(text) else {
                targets.clear();
                break;
            };
            if !cohere && targets.is_empty() && labels.first() == Some(&0) {
                labels.remove(0);
            }
            if labels.is_empty() && given.is_none() {
                if let Some(last) = targets.last_mut() {
                    last.0.push_str(text);
                } else {
                    prefix.push_str(text);
                }
            } else {
                let mut word = std::mem::take(&mut prefix);
                word.push_str(text);
                targets.push((word, labels));
            }
        }
        if let Some(timed) = boundaries::locate(
            scores,
            classes,
            if cohere { 14964 } else { 60 },
            &targets,
            if cohere { 8 } else { 4 },
            edges,
            audio.len(),
        ) {
            return Ok(timed);
        }
        if !cohere {
            let mut labels = Vec::new();
            for (i, text) in groups.iter().enumerate() {
                let mut ids = Vec::new();
                if i > 0 {
                    ids.push(0)
                }
                for c in text.chars() {
                    let Some(id) = self.pieces.iter().position(|v| v == &c.to_string()) else {
                        continue;
                    };
                    ids.push(id)
                }
                labels.push((text.clone(), ids));
            }
            if let Some(timed) =
                boundaries::locate(hidden.read()?.1, 146, 145, &labels, 4, None, audio.len())
            {
                return Ok(timed);
            }
        }
        if given.is_some() {
            return Err(MlError::ShapeMismatch);
        }
        Ok(vec![Timed {
            text: groups.join(" "),
            start: 0.,
            end: audio.len() as f64 / 16000.,
            probability: 0.01,
        }])
    }

    pub(super) fn provider(&self) -> &'static str {
        self.encoder.provider()
    }

    pub(super) fn multilingual(&self) -> bool {
        self.decoder.is_some()
    }
}

fn audible_window(audio: &[f32]) -> Option<std::ops::Range<usize>> {
    let first = audio.iter().position(|&s| s != 0.)?;
    let last = audio.iter().rposition(|&s| s != 0.)? + 1;
    let excess = |silence: usize| silence.saturating_sub(RATE / 2) / HOP * HOP;
    Some(excess(first)..audio.len() - excess(audio.len() - last))
}

pub(super) fn quietest(audio: &[f32]) -> usize {
    let step = RATE / 10;
    audio
        .chunks_exact(step)
        .enumerate()
        .map(|(i, part)| (i * step, part.iter().map(|x| x * x).sum::<f32>()))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map_or(0, |x| x.0)
}

pub(super) fn append(result: &mut Vec<Timed>, start: usize, words: Vec<Timed>) {
    let offset = start as f64 / RATE as f64;
    result.extend(words.into_iter().map(|mut w| {
        w.start += offset;
        w.end += offset;
        w
    }));
}

pub(super) fn best(row: &[f32]) -> Result<usize, MlError> {
    row.iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map(|(i, _)| i)
        .ok_or(MlError::ShapeMismatch)
}
