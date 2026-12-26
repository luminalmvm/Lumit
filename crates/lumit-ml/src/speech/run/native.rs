use super::{fillers, Run, Word, CHUNK, PARAGRAPH, RATE, WINDOW};
use crate::{
    error::MlError,
    session::Session,
    speech::{
        align::Timed,
        cyrillic,
        features::MAX_SAMPLES as COHERE,
        giga,
        recogniser::{append, quietest, Recogniser},
        routes,
        vad::Ear,
        Arch, Engine, Source, Speech,
    },
};
use std::{collections::VecDeque, ops::Range};

fn quiet(audio: &[f32]) -> usize {
    quietest(&audio[WINDOW..COHERE - RATE / 10]) + WINDOW
}

fn split(ear: &mut Ear, audio: &[f32]) -> Result<usize, MlError> {
    ear.reset();
    let mut scores = [1.; 5];
    let mut best = (WINDOW, 5.);
    let context = 24 * RATE;
    for (i, frame) in audio[context..WINDOW].chunks_exact(CHUNK).enumerate() {
        scores[i % scores.len()] = ear.hear(frame)?;
        let at = context + (i.saturating_sub(2)) * CHUNK;
        if at >= 25 * RATE {
            let score = scores.iter().sum::<f32>();
            if score < best.1 {
                best = (at, score);
            }
        }
    }
    Ok(best.0)
}

type Detected = Vec<(Range<usize>, Vec<Timed>)>;

#[derive(Debug)]
enum Words {
    Detected(Detected),
    Native(Vec<Timed>),
    Text(Vec<String>),
}

#[derive(Debug)]
pub(in crate::speech) struct Passage {
    span: Range<usize>,
    words: Words,
    opens: bool,
}

#[derive(Default, Debug)]
pub(in crate::speech) struct Batch {
    pub(in crate::speech) input: crate::speech::stages::Draft,
    pub(in crate::speech) output: crate::speech::stages::Draft,
    passages: Vec<Passage>,
    consumed: usize,
    capacity: usize,
    memory: Option<lumit_budget::Reservation>,
    incremental: bool,
    reported_at: usize,
    detector: Option<Session>,
}

impl Batch {
    fn detector(&mut self, source: &Source) -> Result<&mut Session, MlError> {
        if self.detector.is_none() {
            self.detector = Some(Session::open_on_cpu(&source.path, "vad.onnx", 2)?);
        }
        self.detector.as_mut().ok_or(MlError::PackUnreadable)
    }

    pub(super) fn reserve(&mut self, needed: usize) -> Result<(), MlError> {
        if self.capacity < needed {
            let capacity = needed
                .checked_next_power_of_two()
                .ok_or(MlError::ShapeMismatch)?;
            self.memory = crate::speech::resident::reserve(
                lumit_budget::Tier::Ram,
                (capacity as u64).saturating_mul(4),
            )?;
            self.capacity = capacity;
        }
        Ok(())
    }
}

const BATCH: usize = RATE * 60 * 8;

impl Run<'_> {
    pub fn enable_checkpoints(&mut self) {
        self.state.batch.incremental = true;
    }

    pub(super) fn passage(&mut self, end: usize) -> Option<crate::speech::Checkpoint> {
        let batch = &self.state.batch;
        if !batch.incremental || (batch.reported_at > 0 && end < batch.reported_at + WINDOW) {
            return None;
        }
        let heard = self.checkpoint(self.state.batch.reported_at..end)?;
        self.state.batch.reported_at = end;
        Some(crate::speech::Checkpoint {
            sample: end as u64,
            heard,
        })
    }

    pub(in crate::speech) fn check_cancel(&self) -> Result<(), MlError> {
        if self
            .cancel
            .is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Relaxed))
        {
            return Err(MlError::Cancelled);
        }
        Ok(())
    }

    /// Whisper's words as passages for the word timing model, with the gaps an
    /// "um" belongs in for its voices.
    pub(in crate::speech) fn written(&mut self) -> VecDeque<Passage> {
        let state = &mut self.state;
        let mut words = std::mem::take(&mut state.words);
        words.sort_by(|a, b| a.start.total_cmp(&b.start));
        let at = |seconds: f64| (seconds.max(0.) * RATE as f64) as usize;
        let (mut words, gaps): (Vec<_>, Vec<_>) = fillers(words, &state.voiced)
            .into_iter()
            .partition(|w| w.confidence > 0.);
        state.voiced = gaps.iter().map(|w| (at(w.start), at(w.end))).collect();
        let mut out = VecDeque::<Passage>::new();
        while let Some(first) = words.first() {
            let (from, opens) = (first.start, first.opens);
            let n = (1..words.len())
                .find(|&i| {
                    words[i].start - words[i - 1].end >= PARAGRAPH
                        || words[i].end - from >= 25.
                        || (words[i].opens && words[i].window != words[i - 1].window)
                })
                .unwrap_or(words.len());
            let next = words.get(n).map_or(f64::MAX, |w| w.start);
            let last = words[..n].iter().map(|w| w.end).fold(from, f64::max);
            let before = out.back().map_or(0, |p| p.span.end);
            let start = at(from - 0.25).max(before);
            let end = at((last + 0.25).min(next).max(last + 0.02));
            let offset = start as f64 / RATE as f64;
            let timed = words.drain(..n).map(|w| Timed {
                text: w.text,
                start: w.start - offset,
                end: w.end.max(w.start + 0.01) - offset,
                probability: w.confidence,
            });
            out.push_back(Passage {
                words: Words::Native(timed.collect()),
                span: start..end.min(state.received).max(start),
                opens,
            });
        }
        out
    }

    fn detecting(&self) -> bool {
        self.state.options.language.is_none() && self.speech.russian.is_some()
    }

    fn progress(&self, pass: usize, at: usize) -> f64 {
        if self.step.is_some() {
            return at as f64 / RATE as f64;
        }
        let start = self.state.base;
        let length = self.state.batch.consumed - start;
        let work = pass * length + at.saturating_sub(start).min(length);
        let passes = 1 + usize::from(self.detecting()) + usize::from(self.speech.timing.is_some());
        (start as f64 + work as f64 / passes as f64) / RATE as f64
    }

    pub(in crate::speech) fn native(
        &mut self,
        finish: bool,
        progress: &mut crate::speech::Report<'_>,
    ) -> Result<(), MlError> {
        if self.step.is_some_and(|s| !s.first) {
            self.check_cancel()?;
            let state = &mut self.state;
            let batch = &mut state.batch;
            while batch
                .input
                .spans
                .front()
                .is_some_and(|p| p.span.end <= state.received)
            {
                let part = batch
                    .input
                    .spans
                    .pop_front()
                    .ok_or(MlError::ShapeMismatch)?;
                batch.passages.push(part);
            }
            if finish && !batch.input.spans.is_empty() {
                return Err(MlError::ShapeMismatch);
            }
            batch.consumed = batch
                .input
                .spans
                .front()
                .map_or(state.received, |p| state.received.min(p.span.start));
            if batch.consumed > state.base {
                self.flush_native(progress, finish)?;
            }
            return Ok(());
        }
        loop {
            self.check_cancel()?;
            let state = &mut self.state;
            let base = state.batch.consumed;
            let audio = state
                .audio
                .get(base - state.base..)
                .ok_or(MlError::ShapeMismatch)?;
            let n = audio.len();
            if n == 0 {
                break;
            }
            let (ranges, consumed) = match &self.speech.primary.arch {
                Arch::GigaAm if base != 0 || n > WINDOW => {
                    let detector = state.batch.detector(&self.speech.primary)?;
                    let end = state.detector.analyse(detector, audio, base, finish)?;
                    if !finish && end <= base {
                        break;
                    }
                    state.detector.plan(base, end, finish)
                }
                arch => {
                    let len = match arch {
                        Arch::Parakeet | Arch::QwenLarge | Arch::QwenSmall if n > WINDOW => {
                            split(&mut self.speech.ear, audio)?
                        }
                        Arch::Cohere { .. } if n > COHERE => quiet(audio),
                        _ if finish => n,
                        _ => break,
                    };
                    (std::iter::once(base..base + len).collect(), base + len)
                }
            };
            for range in ranges {
                self.check_cancel()?;
                self.recognise(range)?;
            }
            if consumed == base {
                break;
            }
            self.state.batch.consumed = consumed;
            let batch = &self.state.batch;
            if self.step.is_none() && (self.speech.timing.is_some() || self.detecting()) {
                progress(self.progress(0, consumed), None)?;
            }
            if self.step.is_some()
                || batch.passages.is_empty()
                || consumed - self.state.base >= BATCH
                || (self.speech.timing.is_none() && !self.detecting())
            {
                self.flush_native(progress, finish)?;
            }
        }
        if finish {
            self.flush_native(progress, finish)?;
        }
        Ok(())
    }

    fn recognise(&mut self, span: Range<usize>) -> Result<(), MlError> {
        let state = &mut self.state;
        let mut tail = [0.; 480];
        let audio = samples(&state.audio, state.base, &span, &mut tail)?;
        let language = state.options.language.as_deref();
        let words = if language.is_none() && self.speech.russian.is_some() {
            let detector = state.batch.detector(
                self.speech
                    .russian
                    .as_ref()
                    .ok_or(MlError::PackUnreadable)?,
            )?;
            Words::Detected(
                self.speech
                    .attempt(|speech| detect(audio, detector, speech.russian()?))?,
            )
        } else {
            let cancel = self.cancel;
            self.speech.attempt(|speech| {
                Ok(match speech.engine()? {
                    Engine::Qwen(m) => Words::Text(m.recognise(
                        audio,
                        language.ok_or(MlError::PackUnreadable)?,
                        cancel,
                    )?),
                    Engine::Parakeet(m) => Words::Native(m.recognise(audio)?),
                    Engine::Aligned(m) => Words::Native(m.recognise(audio, language)?),
                    Engine::Whisper(_) => return Err(MlError::PackUnreadable),
                })
            })?
        };
        state.batch.passages.push(Passage {
            span,
            words,
            opens: false,
        });
        Ok(())
    }

    fn flush_native(
        &mut self,
        progress: &mut crate::speech::Report<'_>,
        finish: bool,
    ) -> Result<(), MlError> {
        let mut passages = std::mem::take(&mut self.state.batch.passages);
        if self.step.is_none_or(|s| !s.detect) {
            for passage in &mut passages {
                if let Words::Detected(parts) = &mut passage.words {
                    self.check_cancel()?;
                    let mut tail = [0.; 480];
                    let audio =
                        samples(&self.state.audio, self.state.base, &passage.span, &mut tail)?;
                    let words = self
                        .speech
                        .attempt(|speech| complete(audio, speech, parts))?;
                    passage.words = Words::Native(words);
                    if self.step.is_none() && self.speech.timing.is_some() {
                        progress(self.progress(1, passage.span.end), None)?;
                    }
                }
            }
        }
        if self.step.is_some_and(|s| !s.last) {
            self.state.batch.output.spans.extend(passages.drain(..));
        }
        let fits = self.speech.timing.as_ref().is_some_and(|source| {
            let language = self.state.language.as_deref().unwrap_or_default();
            let mut ids = routes::aligners(language).iter();
            ids.any(|id| source.path.ends_with(id))
        });
        for Passage { span, words, opens } in passages {
            self.check_cancel()?;
            let mut tail = [0.; 480];
            let audio = samples(&self.state.audio, self.state.base, &span, &mut tail)?;
            let timed = match words {
                Words::Text(text) => self.speech.aligner()?.transcribed(audio, text)?,
                Words::Native(mut timed) => {
                    if !timed.is_empty() && fits {
                        self.speech.aligner()?.refine(audio, &mut timed);
                    }
                    timed
                }
                Words::Detected(_) => return Err(MlError::ShapeMismatch),
            };
            self.check_cancel()?;
            let end = span.end;
            self.publish(span, timed, opens);
            let pass = usize::from(self.speech.timing.is_some()) + usize::from(self.detecting());
            let last_window =
                self.step.is_some_and(|s| !s.first) && self.state.batch.input.spans.is_empty();
            let checkpoint = if last_window || (finish && end == self.state.batch.consumed) {
                None
            } else {
                self.passage(end)
            };
            progress(self.progress(pass, end), checkpoint)?;
        }
        if self.step.is_none() && matches!(self.speech.active, crate::speech::Active::Timing(_)) {
            self.speech.release();
        }
        let state = &mut self.state;
        let end = state.batch.consumed;
        state.audio.drain(..end - state.base);
        state.base = end;
        progress(end as f64 / RATE as f64, None)?;
        Ok(())
    }

    fn publish(&mut self, span: Range<usize>, timed: Vec<Timed>, mut opens: bool) {
        let state = &mut self.state;
        let offset = span.start as f64 / RATE as f64;
        let limit = span.end as f64 / RATE as f64;
        for w in timed {
            let start = (offset + w.start).max(offset);
            let end = (offset + w.end).min(limit);
            if end <= start {
                continue;
            }
            state.words.push(Word {
                text: w.text,
                start,
                end,
                confidence: w.probability.clamp(0.01, 1.),
                window: state.windows,
                opens: std::mem::take(&mut opens),
            });
        }
        state.windows += 1;
    }
}

fn samples<'a>(
    buffer: &'a [f32],
    base: usize,
    span: &Range<usize>,
    tail: &'a mut [f32; 480],
) -> Result<&'a [f32], MlError> {
    let audio = buffer
        .get(span.start.saturating_sub(base)..span.end.saturating_sub(base))
        .ok_or(MlError::ShapeMismatch)?;
    if audio.len() < tail.len() {
        tail[..audio.len()].copy_from_slice(audio);
        Ok(tail)
    } else {
        Ok(audio)
    }
}

fn detect(
    audio: &[f32],
    model: &mut Session,
    russian: &mut Recogniser,
) -> Result<Detected, MlError> {
    let mut detector = giga::Stream::default();
    let end = detector.analyse(model, audio, 0, true)?;
    let (ranges, _) = detector.plan(0, end, true);
    let mut passages = Vec::new();
    for span in ranges {
        let words = russian.recognise(&audio[span.clone()], None)?;
        if words
            .iter()
            .filter(|w| cyrillic(&w.text) && w.probability >= 0.5)
            .take(2)
            .count()
            == 2
        {
            passages.push((span, words));
        }
    }
    Ok(passages)
}

fn complete(
    audio: &[f32],
    speech: &mut Speech,
    passages: &Detected,
) -> Result<Vec<Timed>, MlError> {
    let mut recognise = |samples: &[f32]| {
        let Engine::Aligned(m) = speech.engine()? else {
            return Err(MlError::PackUnreadable);
        };
        m.recognise(samples, None)
    };
    let mut result = Vec::new();
    let mut from = 0;
    for (span, words) in passages {
        if span.start >= from + 480 {
            append(&mut result, from, recognise(&audio[from..span.start])?);
        }
        append(&mut result, span.start, words.clone());
        from = span.end;
    }
    if audio.len() >= from + 480 {
        append(&mut result, from, recognise(&audio[from..])?);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_recordings_keep_quiet_samples_on_both_sides_of_every_cut() -> Result<(), MlError> {
        let mut audio = vec![0.4; COHERE * 3 + 17];
        audio[31 * RATE..32 * RATE].fill(0.);
        assert_eq!(quiet(&audio), 31 * RATE);
        audio[26 * RATE..27 * RATE].fill(0.);
        let mut ear = Ear::Loudness;
        assert!((26 * RATE..27 * RATE).contains(&split(&mut ear, &audio)?));
        let mut remaining = &audio[..];
        let mut consumed = 0;
        while remaining.len() > WINDOW {
            let at = split(&mut ear, remaining)?;
            assert!((25 * RATE..=WINDOW).contains(&at));
            consumed += at;
            remaining = &remaining[at..];
        }
        assert_eq!(consumed + remaining.len(), audio.len());
        Ok(())
    }
}
