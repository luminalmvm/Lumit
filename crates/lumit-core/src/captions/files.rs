//! What the subtitle file formats share: their time stamps, their tags, and
//! turning a caption's lines back into timed words.
//!
//! # Thread role and contract
//!
//! Pure text in and out. No IO.

use crate::time::Rational;

use super::cues::{Cue, CueWord};

#[derive(Clone, Copy)]
pub(super) enum Stamp {
    Srt,
    Vtt,
}

/// `at` to the millisecond, as the format writes it. Before nought reads as
/// nought.
pub(super) fn stamp(at: Rational, how: Stamp) -> String {
    let num = i128::from(at.num().max(0));
    let den = i128::from(at.den());
    let ms = (num * 1000 + den / 2) / den;
    let (hours, rest) = (ms / 3_600_000, ms % 3_600_000);
    let (minutes, rest) = (rest / 60_000, rest % 60_000);
    let (seconds, ms) = (rest / 1000, rest % 1000);
    let mark = match how {
        Stamp::Srt => ',',
        Stamp::Vtt => '.',
    };
    format!("{hours:02}:{minutes:02}:{seconds:02}{mark}{ms:03}")
}

pub(super) fn parse_stamp(text: &str) -> Option<Rational> {
    let text = text.trim();
    let (clock, fraction) = match text.rfind([',', '.']) {
        Some(at) => (&text[..at], &text[at + 1..]),
        None => (text, ""),
    };
    let parts: Vec<&str> = clock.split(':').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return None;
    }
    let mut seconds: i64 = 0;
    for part in &parts {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        seconds = seconds
            .checked_mul(60)?
            .checked_add(part.parse::<i64>().ok()?)?;
    }
    if !fraction.bytes().all(|b| b.is_ascii_digit()) || fraction.len() > 9 {
        return None;
    }
    let digits = u32::try_from(fraction.len()).ok()?;
    let scale = 10_i64.checked_pow(digits)?;
    let part = if fraction.is_empty() {
        0
    } else {
        fraction.parse::<i64>().ok()?
    };
    Rational::new(seconds.checked_mul(scale)?.checked_add(part)?, scale).ok()
}

pub(super) fn decode_entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let after = &rest[at..];
        let Some(end) = after.find(';').filter(|&e| e <= 10) else {
            out.push('&');
            rest = &after[1..];
            continue;
        };
        let name = &after[1..end];
        let ch = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            "lrm" | "rlm" => None,
            _ => {
                let code = name
                    .strip_prefix("#x")
                    .or_else(|| name.strip_prefix("#X"))
                    .map_or_else(
                        || name.strip_prefix('#').and_then(|d| d.parse::<u32>().ok()),
                        |hex| u32::from_str_radix(hex, 16).ok(),
                    );
                match code.and_then(char::from_u32) {
                    Some(c) => Some(c),
                    None => {
                        out.push('&');
                        rest = &after[1..];
                        continue;
                    }
                }
            }
        };
        if let Some(ch) = ch {
            out.push(ch);
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

pub(super) fn clean(line: &str) -> String {
    let mut plain = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = rest.find(['<', '{']) {
        plain.push_str(&rest[..at]);
        let (open, after) = rest[at..].split_at(1);
        let close = if open == "{" {
            after.find('}')
        } else if after.starts_with(|c: char| c.is_alphabetic() || c == '/') {
            after.find('>')
        } else {
            None
        };
        rest = if let Some(close) = close {
            &after[close + 1..]
        } else {
            plain.push_str(open);
            after
        };
    }
    plain.push_str(rest);
    spaced_once(&decode_entities(&plain))
}

pub(super) fn spaced_once(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn leans(c: char) -> bool {
    !c.is_alphanumeric() && !c.is_whitespace()
}

/// A line's words: split at spaces, and every character of a script written
/// without spaces made a word of its own, so a caption in Japanese can still be
/// coloured as it is said. Punctuation stays with the word before it.
pub fn words_of(line: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut current = String::new();
    for ch in line.chars() {
        if ch.is_whitespace() {
            if !current.is_empty() {
                words.push(std::mem::take(&mut current));
            }
        } else if !super::cues::unspaced(ch) {
            current.push(ch);
        } else if leans(ch) && (!current.is_empty() || !words.is_empty()) {
            if current.is_empty() {
                if let Some(last) = words.last_mut() {
                    last.push(ch);
                }
            } else {
                current.push(ch);
            }
        } else {
            if !current.is_empty() {
                words.push(std::mem::take(&mut current));
            }
            words.push(ch.to_string());
        }
    }
    if !current.is_empty() {
        words.push(current);
    }
    words
}

/// A caption from its lines and times, its words spread over it by length:
/// a file without word timing still colours them in turn as it plays.
///
/// Lines that all start with a dash are one speaker each, and the dashes are
/// put back when the caption is shown or written. `None` for no words at all.
pub(super) fn cue_of_lines<S: AsRef<str>>(
    lines: &[S],
    start: Rational,
    end: Rational,
) -> Option<Cue> {
    let lines: Vec<&str> = lines
        .iter()
        .map(|l| l.as_ref().trim())
        .filter(|l| !l.is_empty())
        .collect();
    let dashes = lines.len() > 1 && lines.iter().all(|l| l.starts_with('-'));
    let mut texts: Vec<String> = Vec::new();
    let mut breaks = Vec::new();
    for line in &lines {
        let line = if dashes {
            line.trim_start_matches('-').trim_start()
        } else {
            line
        };
        let words = words_of(line);
        if words.is_empty() {
            continue;
        }
        if !texts.is_empty() {
            breaks.push(texts.len());
        }
        texts.extend(words);
    }
    if texts.is_empty() {
        return None;
    }
    let end = end.max(start);
    let mut words: Vec<CueWord> = texts
        .into_iter()
        .map(|text| CueWord {
            text,
            start,
            end,
            speaker: None,
            emphasis: false,
        })
        .collect();
    spread(&mut words, start, end);
    Some(Cue {
        start,
        end,
        words,
        breaks,
        label: None,
        dashes,
        item: None,
        offset: None,
        extra: serde_json::Map::new(),
    })
}

pub(super) fn spread(words: &mut [CueWord], start: Rational, end: Rational) {
    let weigh = |w: &CueWord| i64::try_from(w.text.chars().count()).unwrap_or(1) + 1;
    let total: i64 = words.iter().map(weigh).sum();
    let span = end.checked_sub(start).unwrap_or(Rational::ZERO);
    let at = |weight: i64| -> Rational {
        Rational::new(weight, total.max(1))
            .and_then(|share| span.checked_mul(share))
            .and_then(|offset| start.checked_add(offset))
            .unwrap_or(start)
    };
    let mut gone = 0;
    for word in words {
        word.start = at(gone);
        gone += weigh(word);
        word.end = at(gone);
    }
}

pub(super) type Moment = (usize, Rational);

pub(super) fn letters(text: &str) -> usize {
    text.chars().filter(|c| !c.is_whitespace()).count()
}

pub(super) fn retime(cue: &mut Cue, moments: &[Moment], total: usize) {
    let mut from = 0;
    let begins: Vec<usize> = cue
        .words
        .iter()
        .map(|w| {
            from += letters(&w.text);
            from - letters(&w.text)
        })
        .collect();
    let moment = |at: &usize| moments.iter().rev().find(|(n, _)| n == at).map(|m| m.1);
    if from != total || !begins.iter().any(|at| moment(at).is_some()) {
        return;
    }
    let mut at = cue.start;
    let starts: Vec<Rational> = begins
        .iter()
        .map(|n| {
            at = moment(n).map_or(at, |m| m.clamp(cue.start, cue.end).max(at));
            at
        })
        .collect();
    for (i, word) in cue.words.iter_mut().enumerate() {
        word.start = starts[i];
        word.end = starts
            .get(i + 1)
            .copied()
            .unwrap_or(cue.end)
            .max(word.start);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::super::{srt, vtt};

    #[test]
    fn a_file_written_and_read_back_says_the_same_at_the_same_times() {
        let srt_text =
            "1\r\n00:00:01,000 --> 00:00:03,500\r\n<i>Hello</i> there,\r\nhow are you?\r\n\r\n\
                        00:00:04.250 --> 00:00:06,000 X1:10\n- Fine.\n- Good &amp; you?\n";
        let cues = super::super::read_file("Talk.srt", srt_text).unwrap();
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].lines(), vec!["Hello there,", "how are you?"]);
        assert_eq!(cues[1].lines(), vec!["- Fine.", "- Good & you?"]);

        let again = srt::read(&srt::write(&cues)).unwrap();
        assert_eq!(again, cues);

        let web = vtt::write(&cues, "en");
        assert!(web.starts_with("WEBVTT\nLanguage: en\n"), "{web}");
        let back = super::super::read_file("Talk.vtt", &web).unwrap();
        assert_eq!(back.len(), 2);
        for (a, b) in back.iter().zip(&cues) {
            assert_eq!(a.lines(), b.lines());
            assert_eq!((a.start, a.end), (b.start, b.end));
            let times = |c: &super::super::cues::Cue| -> Vec<_> {
                c.words.iter().map(|w| w.start).collect()
            };
            let ms = |c: &super::super::cues::Cue| -> Vec<i64> {
                times(c)
                    .iter()
                    .map(|t| (t.to_f64() * 1000.0).round() as i64)
                    .collect()
            };
            assert_eq!(ms(a), ms(b));
        }

        let timed = super::super::ttml::write(&cues, "en");
        let back = super::super::read_file("Talk.dfxp", &timed).unwrap();
        assert_eq!(
            back.iter()
                .map(super::super::cues::Cue::lines)
                .collect::<Vec<_>>(),
            cues.iter()
                .map(super::super::cues::Cue::lines)
                .collect::<Vec<_>>()
        );
        assert_eq!(back[1].start, cues[1].start);

        let ass = "[Script Info]\nTitle: x\n\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n\
                   Dialogue: 0,0:00:01.50,0:00:03.00,Default,,0,0,0,,{\\i1}Well,{\\i0} hello\\Nthere\n";
        let read = super::super::read_file("Talk.ass", ass).unwrap();
        assert_eq!(read[0].lines(), vec!["Well, hello", "there"]);
        assert_eq!(read[0].start, crate::time::Rational::new(3, 2).unwrap());
        let drawn = ass.replace("Well,", "{\\pos(1,2)\\p1}m 0 0 l 9 9{\\p0\\pbo4}Well,");
        let read = super::super::read_file("Talk.ass", &drawn).unwrap();
        assert_eq!(read[0].lines(), vec!["Well, hello", "there"]);

        let odd = "1\n00:00:01,000 --> 00:00:02,000\n&#x41;&#66; &bogus; R&D\n\n\
                   2\n00:00:02,000 --> 00:00:03,000\n今日は、晴れ。\n";
        let read = super::super::read_file("Odd.srt", odd).unwrap();
        assert_eq!(read[0].text(), "AB &bogus; R&D");
        let words: Vec<&str> = read[1].words.iter().map(|w| w.text.as_str()).collect();
        assert_eq!(words, ["今", "日", "は、", "晴", "れ。"]);
        assert_eq!(read[1].text(), "今日は、晴れ。");
        let broken =
            super::super::read_file("Bad.srt", "1\n00:00:xx,000 --> 00:00:02,000\nWords\n");
        assert_eq!(
            broken,
            Err(super::super::CaptionsError::Unreadable { line: 2 })
        );

        let plain = "1\n00:00:01,000 --> 00:00:02,000\nCafé “open”\n";
        let mut wide = vec![0xFF, 0xFE];
        wide.extend(plain.encode_utf16().flat_map(u16::to_le_bytes));
        let read = super::super::read_bytes("Wide.srt", &wide).unwrap();
        assert_eq!(read[0].text(), "Café “open”");
        let mut old = b"1\n00:00:01,000 --> 00:00:02,000\nCaf".to_vec();
        old.extend([0xE9, b' ', 0x93, b'o', b'p', b'e', b'n', 0x94, b'\n']);
        let read = super::super::read_bytes("Old.srt", &old).unwrap();
        assert_eq!(read[0].text(), "Café “open”");

        let lrc = "[ar:Someone]\n[00:12.00]First <00:12.50>line\n[00:15.25]Second\n";
        let read = super::super::read_file("Song.lrc", lrc).unwrap();
        assert_eq!(read.len(), 2);
        assert_eq!(read[0].end, read[1].start);
        assert_eq!(
            read[0].words[1].start,
            crate::time::Rational::new(25, 2).unwrap()
        );
        let early = format!("[offset: +500]\n{lrc}");
        let read = super::super::read_file("Song.lrc", &early).unwrap();
        let starts = [&read[0], &read[1]].map(|cue| cue.start.to_f64());
        assert_eq!(starts, [11.5, 14.75]);
        assert_eq!(read[0].words[1].start.to_f64(), 12.0);
        let sung = "[00:12.00]<00:12.00>今日<00:12.50>は<00:13.00>晴れ\n";
        let web = "WEBVTT\n\n00:12.000 --> 00:16.000\n今日<00:12.500>は<00:13.000><c>晴れ</c>\n";
        for (name, text) in [("Song.lrc", sung), ("Song.vtt", web)] {
            let read = super::super::read_file(name, text).unwrap();
            let starts: Vec<f64> = read[0].words.iter().map(|w| w.start.to_f64()).collect();
            assert_eq!(starts, [12.0, 12.0, 12.5, 13.0, 13.0], "{name}");
        }
    }

    #[test]
    fn a_web_caption_keeps_a_less_than_sign() {
        let web = "WEBVTT\n\n00:01.000 --> 00:02.000\n5 &lt; 6 &amp;lt; <i>7</i>\n";
        let read = super::super::read_file("Sum.vtt", web).unwrap();
        assert_eq!(read[0].text(), "5 < 6 &lt; 7");
        let back = vtt::read(&vtt::write(&read, "")).unwrap();
        assert_eq!(back[0].text(), "5 < 6 &lt; 7");
    }

    #[test]
    fn a_loose_bracket_is_not_a_tag() {
        let loose = "1\n00:00:01,000 --> 00:00:02,000\nI <3 <b>you</b> {\\an8}{so\n";
        let read = super::super::read_file("Loose.srt", loose).unwrap();
        assert_eq!(read[0].text(), "I <3 you {so");
    }

    #[test]
    fn timed_text_with_prefixed_tags_and_ticks_is_read() {
        let ebu = "<tt:tt ttp:tickRate=\"100\"><tt:p begin=\"1s\" end=\"2s\"/>\
                   <tt:p begin=\"250t\" end=\"3s\"><tt:span>Hi</tt:span></tt:p></tt:tt>";
        let read = super::super::read_file("Ebu.xml", ebu).unwrap();
        assert_eq!(read[0].text(), "Hi");
        assert_eq!(read[0].start, crate::time::Rational::new(5, 2).unwrap());
    }
}
