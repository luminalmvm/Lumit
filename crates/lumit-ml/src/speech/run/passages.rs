use super::{align::Timed, MlError, Piece, RATE};
use crate::speech::{cyrillic, recogniser::Recogniser};

pub(super) fn automatic(
    audio: &[f32],
    pieces: &[Piece],
    main: &mut Recogniser,
    russian: &mut Recogniser,
) -> Result<Vec<Timed>, MlError> {
    let mut heard = Vec::new();
    let mut at = 0;
    for piece in pieces {
        let start = at;
        at += piece.end - piece.start;
        let part = audio.get(start..at).ok_or(MlError::ShapeMismatch)?;
        if part.len() < 480 {
            continue;
        }
        let words = russian.recognise(part, None, None)?;
        let confident = |w: &&Timed| cyrillic(&w.text) && w.probability >= 0.5;
        let words = if words.iter().filter(confident).take(2).count() >= 2 {
            words
        } else {
            main.recognise(part, None, None)?
        };
        let offset = start as f64 / RATE as f64;
        heard.extend(words.into_iter().map(|mut w| {
            w.start += offset;
            w.end += offset;
            w
        }));
    }
    Ok(heard)
}
