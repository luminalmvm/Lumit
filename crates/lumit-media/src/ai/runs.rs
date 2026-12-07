//! A layer's artwork in runs of one blend mode, and the page with only one
//! run of a layer drawn.
//!
//! # In plain terms
//!
//! Illustrator gives a blend mode to an object, not to a layer. Drawn on its
//! own, a layer has nothing under its objects to blend with, so an object set
//! to Screen comes out as its plain colours: a gradient to black stays black
//! where Illustrator lightens what is below. A layer is therefore split into
//! runs, each a stretch of objects one after another with the same blend
//! mode, and each run becomes a layer of its own carrying that mode.
//!
//! The page's drawing instructions are read here with a small reader of their
//! own, which keeps where each instruction sits in the bytes. A run is drawn
//! by writing the page's instructions again with the painting of the layer's
//! other runs taken out: a fill or an outline becomes the instruction that
//! ends a path without painting it, so a clipping path it carries still
//! clips, and a placed group, picture or shading is left out. The new
//! instructions go on the end of the file as a change, as the layer switches
//! do.

use hayro::hayro_syntax::object::Dict;

/// The most instructions a page may hold for its layers to be split. A
/// detailed drawing holds a few hundred thousand.
const MAX_OPS: usize = 1 << 22;

/// One instruction: its operator and where it and its operands sit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Op {
    /// Where the operator's name sits.
    name: (usize, usize),
    /// Where its first operand starts, or its name when it has none.
    from: usize,
    /// Just past its name, or past the picture of an inline picture.
    to: usize,
    /// Its last operand, when that is a name, without the slash.
    pub(super) last_name: Option<(usize, usize)>,
}

impl Op {
    /// Its operator.
    pub(super) fn name<'a>(&self, data: &'a [u8]) -> &'a [u8] {
        data.get(self.name.0..self.name.1).unwrap_or_default()
    }

    /// Its operands that are numbers, in order.
    pub(super) fn numbers(&self, data: &[u8]) -> Vec<f64> {
        let operands = data.get(self.from..self.name.0).unwrap_or_default();
        operands
            .split(|b| b.is_ascii_whitespace())
            .filter_map(|word| std::str::from_utf8(word).ok()?.parse::<f64>().ok())
            .collect()
    }
}

/// The instructions in `data`, or `None` when they can't be read with
/// certainty.
pub(super) fn ops(data: &[u8]) -> Option<Vec<Op>> {
    let mut out = Vec::new();
    let mut at = 0;
    let mut from = None;
    let mut last_name = None;
    while at < data.len() {
        let byte = *data.get(at)?;
        match byte {
            b'\0' | b'\t' | b'\n' | b'\x0c' | b'\r' | b' ' => at += 1,
            b'%' => {
                while at < data.len() && !matches!(data.get(at), Some(b'\n' | b'\r')) {
                    at += 1;
                }
            }
            b'(' => {
                from.get_or_insert(at);
                last_name = None;
                at = string_end(data, at)?;
            }
            b'<' if data.get(at + 1) == Some(&b'<') => {
                from.get_or_insert(at);
                last_name = None;
                at += 2;
            }
            b'>' if data.get(at + 1) == Some(&b'>') => {
                from.get_or_insert(at);
                at += 2;
            }
            b'<' => {
                from.get_or_insert(at);
                last_name = None;
                at += data.get(at..)?.iter().position(|b| *b == b'>')? + 1;
            }
            b'[' | b']' | b'{' | b'}' => {
                from.get_or_insert(at);
                last_name = None;
                at += 1;
            }
            b')' | b'>' => return None,
            b'/' => {
                from.get_or_insert(at);
                let end = word_end(data, at + 1);
                last_name = Some((at + 1, end));
                at = end;
            }
            _ => {
                let end = word_end(data, at);
                if end == at {
                    return None;
                }
                let word = data.get(at..end)?;
                let operand = matches!(word, b"true" | b"false" | b"null")
                    || word
                        .iter()
                        .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'+' | b'-'));
                if operand {
                    from.get_or_insert(at);
                    last_name = None;
                    at = end;
                    continue;
                }
                let mut op = Op {
                    name: (at, end),
                    from: from.take().unwrap_or(at),
                    to: end,
                    last_name: last_name.take(),
                };
                at = end;
                if word == b"BI" {
                    at = picture_end(data, at)?;
                    op.to = at;
                }
                out.push(op);
                if out.len() > MAX_OPS {
                    return None;
                }
            }
        }
    }
    Some(out)
}

/// Just past a word of regular characters starting at `at`.
fn word_end(data: &[u8], mut at: usize) -> usize {
    while let Some(b) = data.get(at) {
        if matches!(
            b,
            b'\0'
                | b'\t'
                | b'\n'
                | b'\x0c'
                | b'\r'
                | b' '
                | b'('
                | b')'
                | b'<'
                | b'>'
                | b'['
                | b']'
                | b'{'
                | b'}'
                | b'/'
                | b'%'
        ) {
            break;
        }
        at += 1;
    }
    at
}

/// Just past the string that opens at `at`.
fn string_end(data: &[u8], mut at: usize) -> Option<usize> {
    let mut depth = 0usize;
    loop {
        match data.get(at)? {
            b'\\' => at += 1,
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(at + 1);
                }
            }
            _ => {}
        }
        at += 1;
    }
}

/// Just past the `EI` that ends an inline picture whose `BI` ends at `at`.
fn picture_end(data: &[u8], at: usize) -> Option<usize> {
    let white = |b: Option<&u8>| {
        matches!(
            b,
            None | Some(b'\0' | b'\t' | b'\n' | b'\x0c' | b'\r' | b' ')
        )
    };
    let start = at + data.get(at..)?.windows(2).position(|w| w == b"ID")? + 2;
    let mut i = start;
    while i + 1 < data.len() {
        if data.get(i..i + 2) == Some(b"EI")
            && white(i.checked_sub(1).and_then(|p| data.get(p)))
            && white(data.get(i + 2))
        {
            return Some(i + 2);
        }
        i += 1;
    }
    None
}

/// Whether `name` is an operator that puts something on the page.
pub(super) fn paints(name: &[u8]) -> bool {
    matches!(
        name,
        b"f" | b"F"
            | b"f*"
            | b"S"
            | b"s"
            | b"B"
            | b"B*"
            | b"b"
            | b"b*"
            | b"sh"
            | b"Do"
            | b"BI"
            | b"Tj"
            | b"TJ"
            | b"'"
            | b"\""
    )
}

/// A painting instruction of a top-level marked section, and the blend mode
/// it is painted with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Paint {
    /// Which instruction, counted through [`ops`].
    pub op: usize,
    pub blend: String,
}

/// Each top-level marked section of the page, as the name its properties
/// are listed under, with the painting instructions inside it.
pub(super) fn sections(data: &[u8], ops: &[Op], states: &Dict<'_>) -> Vec<(String, Vec<Paint>)> {
    let text = |(from, to): (usize, usize)| {
        String::from_utf8_lossy(data.get(from..to).unwrap_or_default()).into_owned()
    };
    let mut out: Vec<(String, Vec<Paint>)> = Vec::new();
    let mut depth = 0usize;
    let mut blend = vec!["Normal".to_owned()];
    for (index, op) in ops.iter().enumerate() {
        let name = data.get(op.name.0..op.name.1).unwrap_or_default();
        match name {
            b"BDC" => {
                depth += 1;
                if depth == 1 {
                    let key = op.last_name.map(text).unwrap_or_default();
                    out.push((key, Vec::new()));
                }
            }
            b"BMC" => {
                depth += 1;
                if depth == 1 {
                    out.push((String::new(), Vec::new()));
                }
            }
            b"EMC" => depth = depth.saturating_sub(1),
            b"q" => {
                let top = blend.last().cloned().unwrap_or_default();
                blend.push(top);
            }
            b"Q" => {
                if blend.len() > 1 {
                    blend.pop();
                }
            }
            b"gs" => {
                let mode = op
                    .last_name
                    .and_then(|key| states.get::<Dict<'_>>(data.get(key.0..key.1)?))
                    .and_then(|state| mode_of(&state));
                if let (Some(mode), Some(top)) = (mode, blend.last_mut()) {
                    *top = mode;
                }
            }
            _ if depth >= 1 && paints(name) => {
                if let Some((_, list)) = out.last_mut() {
                    list.push(Paint {
                        op: index,
                        blend: blend.last().cloned().unwrap_or_default(),
                    });
                }
            }
            _ => {}
        }
    }
    out
}

/// An graphics state's blend mode, the first of a list naming several.
fn mode_of(state: &Dict<'_>) -> Option<String> {
    use hayro::hayro_syntax::object::{Array, Name};
    let name = state
        .get::<Name<'_>>("BM")
        .or_else(|| state.get::<Array<'_>>("BM")?.iter::<Name<'_>>().next())?;
    let mode = name.as_str();
    Some(if mode == "Compatible" { "Normal" } else { mode }.to_owned())
}

/// The runs of `paints`: the blend mode of each, in order, and which run each
/// painting instruction is in.
pub(super) fn runs(paints: &[&Paint]) -> (Vec<String>, Vec<usize>) {
    let mut modes: Vec<String> = Vec::new();
    let mut of = Vec::with_capacity(paints.len());
    for paint in paints {
        if modes.last() != Some(&paint.blend) {
            modes.push(paint.blend.clone());
        }
        of.push(modes.len() - 1);
    }
    (modes, of)
}

/// `data` with the instructions `drop` names left unpainted.
pub(super) fn without(data: &[u8], ops: &[Op], drop: &[usize]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut at = 0;
    for &index in drop {
        let Some(op) = ops.get(index) else {
            continue;
        };
        let name = data.get(op.name.0..op.name.1).unwrap_or_default();
        // A path is ended without being painted. Anything else goes with its
        // operands, and a line of text still moves to the next line.
        let (from, put): (usize, &[u8]) = match name {
            b"f" | b"F" | b"f*" | b"S" | b"s" | b"B" | b"B*" | b"b" | b"b*" => (op.name.0, b"n"),
            b"'" | b"\"" => (op.from, b" T* "),
            _ => (op.from, b" "),
        };
        out.extend_from_slice(data.get(at..from).unwrap_or_default());
        out.extend_from_slice(put);
        at = op.to;
    }
    out.extend_from_slice(data.get(at..).unwrap_or_default());
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn names(data: &[u8]) -> Vec<String> {
        ops(data)
            .unwrap()
            .iter()
            .map(|op| String::from_utf8_lossy(&data[op.name.0..op.name.1]).into_owned())
            .collect()
    }

    #[test]
    fn instructions_are_read_past_strings_dictionaries_and_pictures() {
        let data = b"/OC /MC0 BDC q /GS3 gs 0 TL/Fm0 Do Q\n(a (b) \\) c) Tj [(x) 3 (y)] TJ\n\
                     /P <</MCID 0>> BDC 1 0 0 1 0 0 cm %note f\nBI /W 1 /H 1 ID \x00EI\x01 EI Q EMC";
        assert_eq!(
            names(data),
            ["BDC", "q", "gs", "TL", "Do", "Q", "Tj", "TJ", "BDC", "cm", "BI", "Q", "EMC"]
        );
        let ops = ops(data).unwrap();
        assert_eq!(&data[ops[4].from..ops[4].to], b"/Fm0 Do");
        let gs = ops[2].last_name.unwrap();
        assert_eq!(&data[gs.0..gs.1], b"GS3");
    }

    #[test]
    fn a_run_left_out_paints_nothing_but_still_clips() {
        let data = b"0 0 m 1 1 l W n 0 0 5 5 re f q /GS3 gs /Fm0 Do Q (hi) '";
        let ops = ops(data).unwrap();
        let painted: Vec<usize> = ops
            .iter()
            .enumerate()
            .filter(|(_, op)| paints(&data[op.name.0..op.name.1]))
            .map(|(i, _)| i)
            .collect();
        let out = without(data, &ops, &painted);
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "0 0 m 1 1 l W n 0 0 5 5 re n q /GS3 gs   Q  T* "
        );
    }

    #[test]
    fn runs_follow_the_blend_mode() {
        let paint = |blend: &str| Paint {
            op: 0,
            blend: blend.to_owned(),
        };
        let list = [
            paint("Normal"),
            paint("Screen"),
            paint("Screen"),
            paint("Normal"),
        ];
        let refs: Vec<&Paint> = list.iter().collect();
        assert_eq!(
            runs(&refs),
            (
                vec![
                    "Normal".to_owned(),
                    "Screen".to_owned(),
                    "Normal".to_owned()
                ],
                vec![0, 1, 1, 2]
            )
        );
    }
}
