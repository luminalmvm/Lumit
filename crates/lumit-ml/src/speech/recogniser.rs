use super::{align::Timed, boundaries, features};
use crate::{
    error::MlError,
    session::{Feed, Held, Place, Session},
};
use std::{collections::BTreeMap, path::Path};

pub(super) const LANGUAGES: [&str; 14] = [
    "ar", "de", "el", "en", "es", "fr", "it", "ja", "ko", "nl", "pl", "pt", "vi", "zh",
];

#[derive(Debug)]
pub(super) struct Recogniser {
    encoder: Session,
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

fn characters(path: &Path) -> Result<BTreeMap<String, usize>, MlError> {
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
    pub(super) fn open(path: &Path, giga: bool) -> Result<Self, MlError> {
        let (encoder, decoder) = Session::speech_model(|provider| {
            if giga {
                Ok((
                    Session::on_device(path, "v4_ctc.int8.onnx", provider)?,
                    None,
                ))
            } else {
                Ok((
                    Session::on_device(path, "encoder_model_q4.onnx", provider)?,
                    Some(Session::on_device(
                        path,
                        "decoder_model_merged_q4.onnx",
                        provider,
                    )?),
                ))
            }
        })?;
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
            decoder,
            pieces,
            targets,
            merges,
            cache,
        })
    }

    fn labels(&self, text: &str) -> Option<Vec<usize>> {
        let mut units = vec!["▁".to_owned()];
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
        units
            .iter()
            .filter(|x| self.decoder.is_none() || *x != "▁")
            .map(|x| self.targets.get(x).copied())
            .collect()
    }

    fn decode(&mut self, hidden: &Held, lang: Option<&str>) -> Result<String, MlError> {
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
        for _ in 0..506 {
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
                    content.extend_from_slice(token.as_bytes())
                }
            }
            past = tensors.collect();
            ids = vec![id as i64];
        }
        Ok(String::from_utf8_lossy(&content).replace('▁', " "))
    }

    fn encode(&mut self, audio: &[f32]) -> Result<Vec<Held>, MlError> {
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
                &[
                    ("e2e_log_probs", Place::Host),
                    ("raw_log_probs", Place::Host),
                ],
            )
        }
    }

    pub(super) fn recognise(
        &mut self,
        audio: &[f32],
        language: Option<&str>,
        given: Option<&[String]>,
    ) -> Result<Vec<Timed>, MlError> {
        let outputs = self.encode(audio)?;
        let hidden = outputs.first().ok_or(MlError::ShapeMismatch)?;
        let cohere = self.decoder.is_some();
        let mut groups = Vec::new();
        let mut native = Vec::new();
        if let Some(text) = given {
            groups.extend_from_slice(text)
        } else if cohere {
            let text = self.decode(hidden, language)?;
            groups.extend(text.split_whitespace().map(str::to_owned));
        } else {
            let (_, logits) = hidden.read()?;
            let mut last = None;
            let mut start = 0;
            let mut end = 0;
            let mut group = String::new();
            for (t, row) in logits.chunks_exact(146).enumerate() {
                let id = best(row)?;
                if last.replace(id) == Some(id) || id == 145 {
                    continue;
                }
                if id == 0 {
                    if !group.is_empty() {
                        groups.push(std::mem::take(&mut group));
                        native.push((start, end));
                    }
                } else {
                    if group.is_empty() {
                        start = t;
                    }
                    end = t + 1;
                    group.push_str(self.pieces.get(id).ok_or(MlError::PackUnreadable)?);
                }
            }
            if !group.is_empty() {
                groups.push(group);
                native.push((start, end));
            }
        }
        if groups.is_empty() {
            return Ok(vec![]);
        }
        let (shape, scores) = outputs.get(1).ok_or(MlError::ShapeMismatch)?.read()?;
        let classes = shape.last().copied().ok_or(MlError::ShapeMismatch)?;
        let edges = outputs.get(2).map(|h| h.read().map(|v| v.1)).transpose()?;
        let mut targets: Vec<(String, Vec<usize>)> = Vec::new();
        for text in &groups {
            let Some(mut labels) = self.labels(text) else {
                targets.clear();
                break;
            };
            if !cohere && targets.is_empty() && labels.first() == Some(&0) {
                labels.remove(0);
            }
            if labels.is_empty() && given.is_none() && !targets.is_empty() {
                if let Some(last) = targets.last_mut() {
                    last.0.push_str(text);
                }
            } else {
                targets.push((text.clone(), labels));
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
        if native.len() == groups.len() {
            return Ok(groups
                .into_iter()
                .zip(native)
                .map(|(text, (a, b))| Timed {
                    text,
                    start: a as f64 * 0.04,
                    end: b as f64 * 0.04,
                    probability: 0.1,
                })
                .collect());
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

fn best(row: &[f32]) -> Result<usize, MlError> {
    row.iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map(|(i, _)| i)
        .ok_or(MlError::ShapeMismatch)
}
