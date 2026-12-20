use super::{Piece, Run, Speakers, Word, CHUNK, RATE, WINDOW};
use crate::{
    error::MlError,
    speech::{
        align::Timed,
        cyrillic,
        features::MAX_SAMPLES as COHERE,
        giga,
        recogniser::{append, quietest, Recogniser},
        vad::Ear,
        Engine,
    },
};
use std::ops::Range;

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

impl Run<'_> {
    pub(super) fn native(&mut self, finish: bool) -> Result<(), MlError> {
        loop {
            let state = &mut self.state;
            let base = state.base;
            let n = state.audio.len();
            if n == 0 {
                break;
            }
            let (ranges, consumed) = match &mut self.speech.engine {
                Engine::Aligned(m) if m.detector.is_some() && (base != 0 || n > WINDOW) => {
                    let detector = m.detector.as_mut().ok_or(MlError::PackUnreadable)?;
                    let end = state
                        .detector
                        .analyse(detector, &state.audio, base, finish)?;
                    if !finish && end <= base {
                        break;
                    }
                    state.detector.plan(base, end, finish)
                }
                engine => {
                    let len = match engine {
                        Engine::Parakeet(_) | Engine::Qwen(_) if n > WINDOW => {
                            split(&mut self.speech.ear, &state.audio)?
                        }
                        Engine::Aligned(m) if m.multilingual() && n > COHERE => quiet(&state.audio),
                        _ if finish => n,
                        _ => break,
                    };
                    (std::iter::once(base..base + len).collect(), base + len)
                }
            };
            for range in ranges {
                self.write_native(range)?;
            }
            if consumed == base {
                break;
            }
            self.state.audio.drain(..consumed - base);
            self.state.base = consumed;
        }
        Ok(())
    }

    fn write_native(&mut self, span: Range<usize>) -> Result<(), MlError> {
        let state = &mut self.state;
        let audio = state
            .audio
            .get(span.start - state.base..span.end - state.base)
            .ok_or(MlError::ShapeMismatch)?;
        let mut tail = [0.; 480];
        let audio = if audio.len() < tail.len() {
            tail[..audio.len()].copy_from_slice(audio);
            &tail[..]
        } else {
            audio
        };
        let language = state.options.language.as_deref();
        let mut timed = match &mut self.speech.engine {
            Engine::Qwen(m) => {
                let text =
                    m.recognise(audio, language.ok_or(MlError::PackUnreadable)?, self.cancel)?;
                self.speech.timing.transcribed(audio, text)?
            }
            Engine::Parakeet(m) => m.recognise(audio)?,
            Engine::Aligned(m) => match (language, self.speech.russian.as_deref_mut()) {
                (None, Some(ru)) => automatic(audio, m, ru)?,
                _ => m.recognise(audio, language, None)?,
            },
            Engine::Whisper(_) => return Err(MlError::PackUnreadable),
        };
        if !matches!(self.speech.engine, Engine::Qwen(_)) {
            self.speech.timing.refine(audio, &mut timed);
        }
        if language.is_none() && !timed.is_empty() {
            let russian = (state.words.is_empty() || state.language.as_deref() == Some("ru"))
                && timed.iter().any(|w| cyrillic(&w.text))
                && !timed
                    .iter()
                    .any(|w| w.text.chars().any(|c| c.is_ascii_alphabetic()));
            state.language = russian.then(|| "ru".into());
        }
        let offset = span.start as f64 / RATE as f64;
        let limit = span.end as f64 / RATE as f64;
        let mut pieces: Vec<Piece> = Vec::new();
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
                opens: false,
            });
            if state.options.speakers != Speakers::Off {
                let start = ((start * RATE as f64) as usize)
                    .saturating_sub(super::PAD)
                    .max(span.start);
                let end = ((end * RATE as f64) as usize + super::PAD).min(span.end);
                if let Some(piece) = pieces.last_mut().filter(|p| p.end >= start) {
                    piece.end = piece.end.max(end);
                } else {
                    pieces.push(Piece {
                        start,
                        end,
                        after_silence: true,
                        cut: false,
                        again: false,
                    });
                }
            }
        }
        state.windows += 1;
        if !pieces.is_empty() {
            self.prints_of(&pieces)?;
        }
        Ok(())
    }
}

fn automatic(
    audio: &[f32],
    main: &mut Recogniser,
    russian: &mut Recogniser,
) -> Result<Vec<Timed>, MlError> {
    let mut detector = giga::Stream::default();
    let model = russian.detector.as_mut().ok_or(MlError::PackUnreadable)?;
    let end = detector.analyse(model, audio, 0, true)?;
    let (ranges, _) = detector.plan(0, end, true);
    let mut passages = Vec::new();
    for span in ranges {
        let words = russian.recognise(&audio[span.clone()], None, None)?;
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
    let mut result = Vec::new();
    let mut from = 0;
    for (span, words) in passages {
        if span.start >= from + 480 {
            append(
                &mut result,
                from,
                main.recognise(&audio[from..span.start], None, None)?,
            );
        }
        append(&mut result, span.start, words);
        from = span.end;
    }
    if audio.len() >= from + 480 {
        append(
            &mut result,
            from,
            main.recognise(&audio[from..], None, None)?,
        );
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
