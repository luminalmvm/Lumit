use super::MlError;
use sentencepiece_rs::SentencePieceProcessor;
use std::ops::Range;
use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

pub(super) struct Tokens {
    pub vocabulary: Vec<i64>,
    pub ids: Vec<usize>,
    pub spans: Vec<Span>,
    pub blank: usize,
}
#[derive(Clone, Copy)]
pub(super) struct Span {
    pub begin: usize,
    pub first: usize,
    pub last: usize,
    pub wildcard: bool,
}

fn normalise(c: char) -> char {
    match c {
        'ţ' => 'ț',
        'ş' => 'ș',
        _ => {
            for zero in ['٠', '۰', '०', '০', '๐'] {
                if let Some(n) = (c as u32).checked_sub(zero as u32).filter(|n| *n < 10) {
                    return (b'0' + n as u8) as char;
                }
            }
            c
        }
    }
}

impl Tokens {
    pub fn new(sp: &SentencePieceProcessor, words: &[&str]) -> Result<Self, MlError> {
        let separator = sp.piece_to_id("▁");
        let blank = sp.model().vocab_size();
        let mut ids = Vec::new();
        let mut spans = Vec::with_capacity(words.len());
        for text in words {
            if text.len() > 4096 {
                return Err(MlError::ShapeMismatch);
            }
            let word: String = text
                .nfkc()
                .map(|c| if matches!(c, '’' | '‘') { '\'' } else { c })
                .filter(|&c| {
                    c.is_alphanumeric() || is_combining_mark(c) || matches!(c, '\'' | '-' | ' ')
                })
                .collect();
            let word = word.trim_matches(['\'', '-', ' ']);
            let encode = |s: &str| sp.encode_to_ids(s).map_err(|_| MlError::PackUnreadable);
            let mut pieces = encode(word)?;
            if pieces.contains(&0) {
                let normalized: String = word.to_lowercase().chars().map(normalise).collect();
                let alt = encode(&normalized)?;
                if !alt.contains(&0) {
                    pieces = alt;
                }
            }
            if pieces.iter().all(|&id| id == separator) {
                pieces = vec![separator, 0];
            }
            let begin = ids.len();
            let first = begin
                + pieces
                    .iter()
                    .position(|&id| id != separator)
                    .ok_or(MlError::ShapeMismatch)?;
            let wildcard = pieces.contains(&0);
            ids.extend(pieces);
            spans.push(Span {
                begin,
                first,
                last: ids.len() - 1,
                wildcard,
            });
            if ids.len() > 752 {
                return Err(MlError::ShapeMismatch);
            }
        }
        let mut vocabulary: Vec<_> = ids
            .iter()
            .copied()
            .chain([0, blank])
            .map(|v| v as i64)
            .collect();
        vocabulary.sort_unstable();
        vocabulary.dedup();
        for id in &mut ids {
            *id = vocabulary
                .binary_search(&(*id as i64))
                .map_err(|_| MlError::ShapeMismatch)?;
        }
        Ok(Self {
            ids,
            spans,
            blank: vocabulary.len() - 1,
            vocabulary,
        })
    }

    pub fn trace(&self, lp: &[f32], bonus: Option<&[f64]>) -> Result<Vec<Range<usize>>, MlError> {
        let width = self.vocabulary.len();
        let frames = lp.len() / width;
        let size = self.ids.len() * 2 + 1;
        if self.ids.is_empty()
            || self.ids.len() + self.ids.windows(2).filter(|p| p[0] == p[1]).count() > frames
        {
            return Err(MlError::ShapeMismatch);
        }
        let mut entry = vec![None; size];
        let mut penalty = vec![0.; size];
        if bonus.is_some() {
            for (i, w) in self.spans.iter().enumerate() {
                entry[w.first * 2 + 1] = Some(i);
                let cost = (0.5 * (2. / (w.last + 1 - w.first) as f64).sqrt()).clamp(0.25, 1.);
                for j in w.first..w.last {
                    penalty[j * 2 + 2] = cost
                }
            }
        }
        let score = |state: usize, t: usize| {
            entry[state]
                .and_then(|i| bonus?.get(i * frames + t))
                .copied()
                .unwrap_or(0.)
        };
        let mut prev = vec![f64::NEG_INFINITY; size];
        let mut next = prev.clone();
        let mut steps = vec![0u8; frames * size];
        prev[0] = lp[self.blank] as f64;
        prev[1] = lp[self.ids[0]] as f64 + score(1, 0);
        for t in 1..frames {
            for u in 0..size {
                let mut best = prev[u];
                let mut shift = 0;
                let gain = score(u, t);
                if u > 0 && prev[u - 1] + gain > best {
                    best = prev[u - 1] + gain;
                    shift = 1;
                }
                if u >= 3
                    && u % 2 == 1
                    && self.ids[u / 2] != self.ids[u / 2 - 1]
                    && prev[u - 2] + gain > best
                {
                    best = prev[u - 2] + gain;
                    shift = 2;
                }
                let id = if u % 2 == 0 {
                    self.blank
                } else {
                    self.ids[u / 2]
                };
                next[u] = best + (lp[t * width + id] as f64 - penalty[u]);
                steps[t * size + u] = shift;
            }
            std::mem::swap(&mut prev, &mut next);
        }
        let mut u = if prev[size - 1] >= prev[size - 2] {
            size - 1
        } else {
            size - 2
        };
        if !prev[u].is_finite() {
            return Err(MlError::ShapeMismatch);
        }
        let mut path = vec![0..0; self.ids.len()];
        for t in (0..frames).rev() {
            if u % 2 == 1 {
                let r = &mut path[u / 2];
                r.start = t;
                if r.end == 0 {
                    r.end = t + 1
                }
            }
            u -= steps[t * size + u] as usize;
        }
        Ok(path)
    }
}
