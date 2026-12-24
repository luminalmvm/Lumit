//! Lyric (`.lrc`) files: read.
//!
//! # In plain terms
//!
//! A song's words, one line to a moment: `[01:02.50]and the line`. Each line
//! becomes a caption that stays up until the next one starts. An enhanced file
//! also times each word, `<01:02.80>`, and those times are kept, so the words
//! of a lyric caption can light up as they are sung.
//!
//! # Thread role and contract
//!
//! Pure text in and out. No IO.

use crate::time::Rational;

use super::{
    cues::Cue,
    files::{clean, cue_of_lines, letters, retime},
    CaptionsError,
};

const LAST_SECONDS: i64 = 4;

pub fn read(text: &str) -> Result<Vec<Cue>, CaptionsError> {
    let text = text.trim_start_matches('\u{feff}');
    let mut sung: Vec<(Rational, String)> = Vec::new();
    let early = text.lines().find_map(offset).unwrap_or(Rational::ZERO);
    let time = |text: &str| Some(time(text)?.checked_sub(early).ok()?.max(Rational::ZERO));
    for line in text.lines() {
        let mut rest = line.trim();
        let mut moments = Vec::new();
        while let Some(after) = rest.strip_prefix('[') {
            let Some(close) = after.find(']') else {
                break;
            };
            match time(&after[..close]) {
                Some(at) => moments.push(at),
                // A tag such as [ar:...] carries no words.
                None if moments.is_empty() => {
                    rest = "";
                    break;
                }
                None => break,
            }
            rest = &after[close + 1..];
            if rest.trim_start().starts_with('[') {
                rest = rest.trim_start();
            }
        }
        for at in moments {
            sung.push((at, rest.to_owned()));
        }
    }
    sung.sort_by_key(|(at, _)| *at);
    let mut cues = Vec::new();
    for (i, (start, words)) in sung.iter().enumerate() {
        let end = sung.get(i + 1).map_or_else(
            || {
                start
                    .checked_add(Rational::new(LAST_SECONDS, 1).unwrap_or(Rational::ONE))
                    .unwrap_or(*start)
            },
            |(next, _)| *next,
        );
        if let Some(cue) = timed(words, *start, end, time) {
            cues.push(cue);
        }
    }
    if cues.is_empty() {
        return Err(CaptionsError::Empty);
    }
    Ok(cues)
}

fn offset(line: &str) -> Option<Rational> {
    let (name, rest) = line.trim().strip_prefix('[')?.split_once(':')?;
    let (milliseconds, _) = rest.split_once(']')?;
    (name.trim().eq_ignore_ascii_case("offset")).then_some(())?;
    Rational::new(milliseconds.trim().parse().ok()?, 1000).ok()
}

fn timed(
    line: &str,
    start: Rational,
    end: Rational,
    time: impl Fn(&str) -> Option<Rational>,
) -> Option<Cue> {
    let mut plain = String::new();
    let mut moments = Vec::new();
    let mut rest = line;
    while let Some(ch) = rest.chars().next() {
        let tag = match ch {
            '<' => rest[1..].split_once('>'),
            '[' => rest[1..].split_once(']'),
            _ => None,
        };
        if let Some((at, after)) = tag.and_then(|(tag, after)| Some((time(tag)?, after))) {
            moments.push((letters(&plain), at));
            rest = after;
            continue;
        }
        plain.push(ch);
        rest = &rest[ch.len_utf8()..];
    }
    let mut cue = cue_of_lines(&[clean(&plain)], start, end)?;
    retime(&mut cue, &moments, letters(&plain));
    Some(cue)
}

/// `mm:ss.xx`, `mm:ss:xx` or `mm:ss`.
fn time(text: &str) -> Option<Rational> {
    let (minutes, seconds) = text.trim().split_once(':')?;
    let minutes: i64 = minutes.parse().ok()?;
    let (whole, fraction) = seconds.split_once(['.', ':']).unwrap_or((seconds, "0"));
    let whole: i64 = whole.parse().ok()?;
    let digits = u32::try_from(fraction.len()).ok()?;
    let scale = 10_i64.checked_pow(digits)?;
    let part: i64 = fraction.parse().ok()?;
    let total = minutes.checked_mul(60)?.checked_add(whole)?;
    Rational::new(total.checked_mul(scale)?.checked_add(part)?, scale).ok()
}
