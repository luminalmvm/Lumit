//! Timed Text (`.ttml`, `.dfxp`, `.xml`) captions: read and written.
//!
//! # In plain terms
//!
//! The XML subtitle file broadcasters and streaming services ask for. Lumit
//! writes the plain text profile: one paragraph a caption, its lines broken
//! with `<br/>`, its times as clock times. Reading takes the paragraphs of any
//! TTML file, whatever styling or regions it carries, and keeps their words
//! and times.
//!
//! # Thread role and contract
//!
//! Pure text in and out. No IO.

use crate::time::Rational;

use super::{
    cues::Cue,
    files::{clean, cue_of_lines, decode_entities, stamp, Stamp},
    CaptionsError,
};

#[must_use]
pub fn write(cues: &[Cue], language: &str) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<tt xmlns=\"http://www.w3.org/ns/ttml\"",
    );
    if !language.is_empty() {
        out.push_str(" xml:lang=\"");
        out.push_str(&escape(language));
        out.push('"');
    }
    out.push_str(">\n  <body>\n    <div>\n");
    for cue in cues {
        let lines = cue.lines();
        if lines.is_empty() {
            continue;
        }
        out.push_str("      <p begin=\"");
        out.push_str(&stamp(cue.start, Stamp::Vtt));
        out.push_str("\" end=\"");
        out.push_str(&stamp(cue.end.max(cue.start), Stamp::Vtt));
        out.push_str("\">");
        let lines: Vec<String> = lines.iter().map(|l| escape(l)).collect();
        out.push_str(&lines.join("<br/>"));
        out.push_str("</p>\n");
    }
    out.push_str("    </div>\n  </body>\n</tt>\n");
    out
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub fn read(text: &str) -> Result<Vec<Cue>, CaptionsError> {
    let clock = Clock::of(text);
    let mut found: Vec<(Rational, Option<Rational>, Vec<String>)> = Vec::new();
    let mut around: Vec<Rational> = Vec::new();
    let mut rest = text;
    let mut consumed = 0;
    while let Some(at) = find_tag(rest, "p") {
        let unreadable = CaptionsError::Unreadable {
            line: line_of(text, consumed + at),
        };
        clock.enter(&rest[..at], &mut around);
        let tag_end = rest[at..]
            .find('>')
            .map(|e| at + e)
            .ok_or(unreadable.clone())?;
        let tag = &rest[at..=tag_end];
        if tag.ends_with("/>") {
            consumed += tag_end + 1;
            rest = &rest[tag_end + 1..];
            continue;
        }
        let name = tag[1..]
            .split(|c: char| c.is_whitespace() || c == '>')
            .next()
            .unwrap_or("p");
        let closing = format!("</{name}>");
        let close = rest[tag_end..]
            .find(&closing)
            .map(|e| tag_end + e)
            .ok_or(unreadable.clone())?;
        let body = &rest[tag_end + 1..close];
        let own = clock.span(tag).ok_or(unreadable.clone())?;
        let mut inside = Vec::new();
        let mut spans = body;
        while let Some(at) = find_tag(spans, "span") {
            spans = &spans[at..];
            let end = spans.find('>').map_or(spans.len(), |e| e + 1);
            inside.push(clock.span(&spans[..end]).ok_or(unreadable.clone())?);
            spans = &spans[end..];
        }
        let begin = own.0.or_else(|| inside.iter().filter_map(|s| s.0).min());
        if begin.is_none() && around.iter().all(|at| *at == Rational::ZERO) {
            return Err(unreadable);
        }
        let from = around
            .iter()
            .try_fold(Rational::ZERO, |sum, at| sum.checked_add(*at))
            .ok()
            .ok_or(unreadable.clone())?;
        let begin = begin.unwrap_or(Rational::ZERO);
        let within = own.0.unwrap_or(Rational::ZERO);
        let end = own.1.or_else(|| {
            let last = inside.iter().filter_map(|s| s.1).max()?;
            within.checked_add(last).ok()
        });
        let later = |at: Rational| from.checked_add(at).unwrap_or(at);
        let lines = split_breaks(body).iter().map(|l| clean(l)).collect();
        found.push((later(begin), end.map(later), lines));
        consumed += close + closing.len();
        rest = &rest[close + closing.len()..];
    }
    found.sort_by_key(|(start, _, _)| *start);
    let starts: Vec<Rational> = found.iter().map(|(start, _, _)| *start).collect();
    let mut cues = Vec::new();
    for (start, end, lines) in found {
        let end = end
            .or_else(|| starts.iter().find(|next| **next > start).copied())
            .or_else(|| start.checked_add(Rational::new(4, 1).ok()?).ok())
            .unwrap_or(start);
        cues.extend(cue_of_lines(&lines, start, end.max(start)));
    }
    if cues.is_empty() {
        return Err(CaptionsError::Empty);
    }
    Ok(cues)
}

fn find_tag(text: &str, name: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(at) = text[from..].find('<') {
        let at = from + at;
        let rest = &text[at + 1..];
        // The element's own name and no further, so a long file is read once.
        let end = rest
            .find(|c: char| !(c.is_alphanumeric() || c == ':'))
            .unwrap_or(rest.len());
        let local = rest[..end].rsplit(':').next().unwrap_or_default();
        if local == name && rest[end..].starts_with(|c: char| c.is_whitespace() || c == '>') {
            return Some(at);
        }
        from = at + 1;
    }
    None
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    let mut from = 0;
    while let Some(at) = tag[from..].find(name) {
        let at = from + at;
        let before = tag[..at].chars().next_back();
        let after = &tag[at + name.len()..];
        if before.is_some_and(char::is_whitespace) {
            if let Some(value) = after.trim_start().strip_prefix('=') {
                let value = value.trim_start();
                let quote = value.chars().next()?;
                if quote == '"' || quote == '\'' {
                    let value = &value[1..];
                    let end = value.find(quote)?;
                    return Some(decode_entities(&value[..end]));
                }
            }
        }
        from = at + name.len();
    }
    None
}

fn split_breaks(body: &str) -> Vec<String> {
    let mut lines = vec![String::new()];
    let mut rest = body;
    while let Some(at) = rest.find('<') {
        if let Some(line) = lines.last_mut() {
            line.push_str(&rest[..at]);
        }
        let end = rest[at..].find('>').map_or(rest.len(), |e| at + e + 1);
        let tag = &rest[at..end];
        let name = tag
            .trim_start_matches('<')
            .trim_start_matches('/')
            .split(|c: char| c.is_whitespace() || c == '/' || c == '>')
            .next()
            .unwrap_or("");
        if name.rsplit(':').next() == Some("br") {
            lines.push(String::new());
        }
        rest = &rest[end..];
    }
    if let Some(line) = lines.last_mut() {
        line.push_str(rest);
    }
    lines
}

struct Clock {
    frames: i64,
    rate: Rational,
    ticks: Rational,
    counted: bool,
}

impl Clock {
    fn of(text: &str) -> Self {
        let tag = find_tag(text, "tt")
            .and_then(|at| Some(&text[at..at + text[at..].find('>')?]))
            .unwrap_or("");
        let number = |name: &str| {
            let value = attribute(tag, name)?.trim().parse::<i64>().ok()?;
            (value > 0).then_some(value)
        };
        let frames = number("ttp:frameRate").unwrap_or(30);
        let times = attribute(tag, "ttp:frameRateMultiplier").and_then(|m| {
            let (over, under) = m.trim().split_once([' ', ':'])?;
            let (over, under) = (over.trim().parse().ok()?, under.trim().parse().ok()?);
            let times = Rational::new(over, under).ok()?;
            (times > Rational::ZERO).then_some(times)
        });
        let whole = |n: i64| Rational::new(n, 1).unwrap_or(Rational::ONE);
        let rate = times
            .and_then(|times| whole(frames).checked_mul(times).ok())
            .unwrap_or(whole(frames));
        let says = |name: &str, value: &str| attribute(tag, name).is_some_and(|v| v == value);
        Self {
            frames,
            rate,
            ticks: number("ttp:tickRate").map_or(rate, whole),
            counted: says("ttp:timeBase", "smpte")
                && attribute(tag, "ttp:dropMode").is_none_or(|m| m == "nonDrop"),
        }
    }

    fn enter(&self, text: &str, around: &mut Vec<Rational>) {
        let mut rest = text;
        while let Some(at) = rest.find('<') {
            rest = &rest[at + 1..];
            let tag = &rest[..rest.find('>').unwrap_or(rest.len())];
            let name = tag
                .trim_start_matches('/')
                .split(|c: char| c.is_whitespace() || c == '/')
                .next()
                .and_then(|name| name.rsplit(':').next());
            if !matches!(name, Some("body" | "div")) || tag.ends_with('/') {
                continue;
            }
            if tag.starts_with('/') {
                around.pop();
            } else {
                let begin = self.span(tag).and_then(|(begin, _)| begin);
                around.push(begin.unwrap_or(Rational::ZERO));
            }
        }
    }

    /// When `tag` begins and ends, `None` for a time that can't be read.
    fn span(&self, tag: &str) -> Option<(Option<Rational>, Option<Rational>)> {
        let read = |name: &str| match attribute(tag, name) {
            Some(value) => self.time(&value).map(Some),
            None => Some(None),
        };
        let (begin, mut end) = (read("begin")?, read("end")?);
        if end.is_none() {
            let from = begin.unwrap_or(Rational::ZERO);
            end = read("dur")?.and_then(|dur| from.checked_add(dur).ok());
        }
        Some((begin, end))
    }

    /// A TTML time: a clock time with fractions or frames, or an offset in
    /// hours, minutes, seconds, milliseconds, frames or ticks.
    fn time(&self, text: &str) -> Option<Rational> {
        let text = text.trim();
        let whole = |n: i64| Rational::new(n, 1).ok();
        // A clock that counts frames runs at the written rate, not the true one.
        let clock = |at: Rational| {
            if self.counted {
                at.checked_mul(whole(self.frames)?)
                    .ok()?
                    .checked_div(self.rate)
                    .ok()
            } else {
                Some(at)
            }
        };
        if let Some(at) = super::files::parse_stamp(text) {
            return clock(at);
        }
        if let Some((at, frames)) = text.rsplit_once(':').filter(|(at, _)| at.contains(':')) {
            let frames = whole(frames.parse().ok()?)?.checked_div(self.rate).ok()?;
            let at = clock(super::files::parse_stamp(at)?)?;
            return at.checked_add(frames).ok();
        }
        let split = text.find(|c: char| c.is_ascii_alphabetic())?;
        let (number, unit) = text.split_at(split);
        let value: f64 = number.trim().parse().ok()?;
        let seconds = match unit {
            "h" => value * 3600.0,
            "m" => value * 60.0,
            "s" => value,
            "ms" => value / 1000.0,
            "f" => value / self.rate.to_f64(),
            "t" => value / self.ticks.to_f64(),
            _ => return None,
        };
        Rational::from_f64_on_grid(seconds.max(0.0), 1000).ok()
    }
}

/// The line, counted from one, that byte `at` of `text` is on.
fn line_of(text: &str, at: usize) -> usize {
    text.get(..at).map_or(1, |t| t.matches('\n').count() + 1)
}
