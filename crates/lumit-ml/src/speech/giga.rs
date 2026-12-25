use super::{
    align::Timed,
    features,
    mel::{HOP, RATE, WINDOW},
    recogniser::best,
};
use crate::{
    error::MlError,
    session::{Feed, Place, Session},
};
use std::ops::Range;

const STEP: usize = 4 * HOP;
const BLOCK: usize = 10 * RATE;
const GAP: usize = 7 * RATE / 10;
const PAD: usize = RATE / 5;
const MARGIN: usize = 3 * RATE;
const LIMIT: usize = WINDOW - GAP - RATE / 1000;

pub(super) fn words(
    logits: &[f32],
    pieces: &[String],
    samples: usize,
) -> Result<Vec<Timed>, MlError> {
    if pieces.len() != 146 || !logits.len().is_multiple_of(pieces.len()) || logits.is_empty() {
        return Err(MlError::ShapeMismatch);
    }
    let shift = samples as f64 / RATE as f64 / (logits.len() / pieces.len()) as f64;
    let mut result = Vec::new();
    let mut text = String::new();
    let mut last = None;
    let (mut start, mut end, mut count, mut score) = (0, 0, 0, 0.);
    for (t, row) in logits
        .chunks_exact(pieces.len())
        .chain(std::iter::once(&[][..]))
        .enumerate()
    {
        let id = if row.is_empty() { 0 } else { best(row)? };
        if last.replace(id) == Some(id) || id == 145 {
            continue;
        }
        let sentence = id != 0
            && pieces[id].starts_with(char::is_alphabetic)
            && text.ends_with(['.', '!', '?', '…'])
            && text.chars().filter(|ch| ch.is_alphabetic()).count() > 1;
        if id == 0 || sentence {
            if count > 0 {
                result.push(Timed {
                    text: std::mem::take(&mut text),
                    start: start as f64 * shift,
                    end: end as f64 * shift,
                    probability: score / count as f32,
                });
                count = 0;
                score = 0.;
            } else if !text.is_empty() {
                if let Some(previous) = result.last_mut() {
                    previous.text.push_str(&text);
                    text.clear();
                }
            }
        }
        if id != 0 {
            text.push_str(&pieces[id]);
            if !pieces[id].chars().any(char::is_alphanumeric) {
                continue;
            }
            if count == 0 {
                start = t;
            }
            end = t + 1;
            count += 1;
            score += row[id].exp();
        }
    }
    Ok(result)
}

#[derive(Default, Debug)]
pub(super) struct Stream {
    scores: Vec<f32>,
    origin: usize,
    next: usize,
    continuation: bool,
}

impl Stream {
    pub(super) fn analyse(
        &mut self,
        model: &mut Session,
        audio: &[f32],
        base: usize,
        finish: bool,
    ) -> Result<usize, MlError> {
        let end = base + audio.len();
        while self.next + BLOCK + HOP <= end || (finish && self.next + 2 * HOP <= end) {
            let from = self.next.checked_sub(base).ok_or(MlError::ShapeMismatch)?;
            let to = (from + BLOCK + HOP).min(audio.len());
            let (n, data) = features::extract(&audio[from..to], features::Frontend::VoiceActivity)?;
            let out = model.bound(
                &[
                    ("features", Feed::F32(&[1, 64, n], &data)),
                    ("lengths", Feed::I64(&[1], &[n as i64])),
                ],
                &[("logits", Place::Host)],
            )?;
            let (_, logits) = out.first().ok_or(MlError::ShapeMismatch)?.read()?;
            if logits.len() != n.div_ceil(4) {
                return Err(MlError::ShapeMismatch);
            }
            self.scores
                .extend(logits.iter().map(|v| 1. / (1. + (-v).exp())));
            self.next += BLOCK;
        }
        Ok(if finish { end } else { self.next })
    }

    pub(super) fn plan(
        &mut self,
        base: usize,
        end: usize,
        finish: bool,
    ) -> (Vec<Range<usize>>, usize) {
        let mut segments = Vec::new();
        let mut start = self.continuation.then_some(base);
        let mut quiet = None;
        for (i, &prob) in self.scores.iter().enumerate() {
            let at = self.origin + i * STEP;
            if at < base || at >= end {
                continue;
            }
            if prob >= 0.5 {
                start.get_or_insert(at);
                quiet = None;
            } else if prob < 0.35 {
                if let Some(from) = start {
                    let until = *quiet.get_or_insert(at);
                    if at + STEP - until >= RATE / 10 {
                        if until - from > RATE / 10 {
                            self.divide(from, until, &mut segments);
                        }
                        start = None;
                        quiet = None;
                    }
                }
            }
        }
        if let Some(from) = start {
            if end - from > RATE / 10 {
                self.divide(from, end, &mut segments);
            }
        }
        let mut ranges = Vec::new();
        let mut consumed = base;
        let mut rest = segments.as_slice();
        while let Some(first) = rest.first() {
            let count = rest
                .windows(2)
                .take_while(|pair| pair[1].start - pair[0].end <= GAP)
                .count()
                + 1;
            let (group, tail) = rest.split_at(count);
            let stop = group[count - 1].end;
            let mut left = first.start.saturating_sub(PAD).max(base);
            let pending = !finish && end - stop < GAP + RATE / 5;
            if pending && end - left < 2 * WINDOW {
                consumed = consumed.max(left);
                break;
            }
            let right = (stop + PAD).min(end);
            while right - left > WINDOW {
                let split = group
                    .windows(2)
                    .map(|p| (p[1].start - p[0].end, (p[1].start + p[0].end) / 2))
                    .filter(|&(_, mid)| mid > left && mid <= left + WINDOW)
                    .max()
                    .map_or(left + WINDOW, |(_, mid)| mid);
                ranges.push(left..split);
                left = split;
                if pending {
                    break;
                }
            }
            if pending {
                self.continuation = group.iter().any(|r| r.start == left);
                consumed = left;
                break;
            }
            ranges.push(left..right);
            consumed = right;
            self.continuation = false;
            rest = tail;
        }
        if finish {
            consumed = end;
        } else if rest.is_empty() {
            consumed = consumed.max(end.saturating_sub(RATE));
        }
        let forget = ((consumed - self.origin) / STEP).min(self.scores.len());
        self.scores.drain(..forget);
        self.origin += forget * STEP;
        (ranges, consumed)
    }

    fn divide(&self, start: usize, end: usize, segments: &mut Vec<Range<usize>>) {
        if end - start <= LIMIT {
            segments.push(start..end);
            return;
        }
        let parts = (end - start).div_ceil(LIMIT);
        let split = self
            .scores
            .iter()
            .enumerate()
            .map(|(i, p)| (self.origin + i * STEP, p))
            .filter(|&(pos, _)| {
                pos >= start + MARGIN
                    && pos < end - MARGIN
                    && (pos - start).div_ceil(LIMIT) + (end - pos).div_ceil(LIMIT) == parts
            })
            .min_by(|a, b| a.1.total_cmp(b.1))
            .map_or(start + (end - start) / parts, |x| x.0);
        self.divide(start, split, segments);
        self.divide(split, end, segments);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_punctuation_leaves_the_following_pause_editable() -> Result<(), MlError> {
        let mut pieces = vec![String::new(); 146];
        pieces[1] = "да".into();
        pieces[2] = ".".into();
        let mut logits = vec![-20.; 146 * 25];
        for (i, row) in logits.chunks_exact_mut(146).enumerate() {
            row[match i {
                0 => 1,
                24 => 2,
                _ => 145,
            }] = 0.;
        }
        let timed = words(&logits, &pieces, RATE)?;
        assert_eq!(timed.len(), 1);
        assert_eq!(timed[0].text, "да.");
        assert_eq!(timed[0].end, 0.04);
        Ok(())
    }

    #[test]
    fn uninterrupted_speech_survives_every_stream_boundary() {
        let mut stream = Stream::default();
        let mut base = 0;
        for block in 1..=90 {
            stream.scores.extend(std::iter::repeat_n(0.9, BLOCK / STEP));
            let (segments, until) = stream.plan(base, block * BLOCK, block == 90);
            for span in segments {
                assert_eq!(span.start, base);
                assert!((1..=WINDOW).contains(&span.len()));
                base = span.end;
            }
            assert_eq!(base, until);
            assert!(block * BLOCK - base < 2 * WINDOW);
        }
        assert_eq!(base, 90 * BLOCK);
    }
}
