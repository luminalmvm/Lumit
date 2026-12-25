use crate::ShareError;
use serde::Serialize;
use std::io::{self, BufWriter, Write};

const ANY_MESSAGE_MAY_TAKE: u64 = 64 << 20;
pub(crate) const A_GRADE_MAY_TAKE: u64 = 64 << 20;
const PER_BYTE_SENT: u64 = 4096;
const PER_BYTE_OF_THE_LONGEST: u64 = 32;
const NO_MESSAGE_TAKES_OVER: u64 = 4 << 30;
const NO_TEXT_TAKES_OVER_PER_BYTE: u64 = 720;
const DEEPEST_READ: usize = 128;
const ALLOCATION: u64 = 24;
const ONE_VALUE: u64 = 32;
const ARRAY_STARTS_WITH: u64 = 4;
const OBJECT_NODE: u64 = 760;
const FIRST_NODE_HOLDS: u64 = 11;
const EACH_NODE_AFTER_HOLDS: u64 = 5;
const EMPTY_IN_A_LIST: u64 = 2048;
const NULL_IN_A_LIST: u64 = 512;
const PER_BYTE_OF_A_STRING_REFUSED: u64 = 18;

pub(crate) fn allowed(sent: usize, limit: u32) -> u64 {
    let sent = (sent as u64).saturating_mul(PER_BYTE_SENT);
    most(limit).min(ANY_MESSAGE_MAY_TAKE.saturating_add(sent))
}

pub(crate) fn sent_for(takes: u64) -> usize {
    let sent = takes.saturating_sub(ANY_MESSAGE_MAY_TAKE);
    sent.div_ceil(PER_BYTE_SENT) as usize
}

pub(crate) fn most(limit: u32) -> u64 {
    NO_MESSAGE_TAKES_OVER.min(u64::from(limit) * PER_BYTE_OF_THE_LONGEST)
}

pub(crate) fn written_again(text: &[u8]) -> u64 {
    ANY_MESSAGE_MAY_TAKE.max(weight(text).saturating_mul(2))
}

pub(crate) fn within(text: &[u8], most: u64) -> Result<(), ShareError> {
    if (text.len() as u64).saturating_mul(NO_TEXT_TAKES_OVER_PER_BYTE) <= most {
        return Ok(());
    }
    held_to(weight(text), most).map(|_| ())
}

pub(crate) fn written(value: &impl Serialize) -> Result<u64, ShareError> {
    let mut weight = Weight::default();
    let mut text = BufWriter::new(&mut weight);
    serde_json::to_writer(&mut text, value)?;
    text.flush()?;
    drop(text);
    held_to(weight.total(), most(u32::MAX))
}

pub(crate) fn held_to(size: u64, limit: u64) -> Result<u64, ShareError> {
    if size > limit {
        return Err(ShareError::TooLarge { size, limit });
    }
    Ok(size)
}

pub(crate) fn weight(text: &[u8]) -> u64 {
    let mut weight = Weight::default();
    weight.add(text);
    weight.total()
}

struct Open {
    object: bool,
    held: u64,
}

#[derive(Default)]
struct Weight {
    takes: u64,
    longest: u64,
    string: Option<u64>,
    escaped: bool,
    opened: Option<bool>,
    open: Vec<Open>,
    too_deep: bool,
}

impl Weight {
    fn total(&self) -> u64 {
        if self.too_deep {
            return u64::MAX;
        }
        self.takes + self.longest * PER_BYTE_OF_A_STRING_REFUSED
    }

    fn add(&mut self, mut text: &[u8]) {
        self.takes += text.len() as u64;
        while let (Some(first), false) = (text.first(), self.too_deep) {
            if let Some(long) = self.string {
                text = self.string(long, text);
                continue;
            }
            if let Some(object) = self.opened.take() {
                if matches!(first, b']' | b'}') {
                    text = &text[1..];
                    if self.in_a_list() {
                        self.takes += EMPTY_IN_A_LIST;
                    }
                } else {
                    self.open(object);
                }
                continue;
            }
            let marks = |b: &u8| matches!(b, b'"' | b'[' | b']' | b'{' | b'}' | b',' | b'n');
            let Some(at) = text.iter().position(marks) else {
                return;
            };
            match text[at] {
                b'"' => self.string = Some(0),
                b'[' => self.opened = Some(false),
                b'{' => self.opened = Some(true),
                b',' => self.another(),
                b'n' if self.in_a_list() => self.takes += NULL_IN_A_LIST,
                b'n' => {}
                _ => {
                    self.open.pop();
                }
            }
            text = &text[at + 1..];
        }
    }

    fn string<'a>(&mut self, long: u64, text: &'a [u8]) -> &'a [u8] {
        if std::mem::take(&mut self.escaped) {
            self.string = Some(long + 1);
            return &text[1..];
        }
        let Some(at) = text.iter().position(|b| matches!(b, b'"' | b'\\')) else {
            self.string = Some(long + text.len() as u64);
            return &[];
        };
        let long = long + at as u64 + 1;
        self.escaped = text[at] == b'\\';
        self.string = self.escaped.then_some(long);
        if self.string.is_none() && long > 1 {
            self.takes += long + ALLOCATION;
            self.longest = long.max(self.longest);
        }
        &text[at + 1..]
    }

    fn in_a_list(&self) -> bool {
        self.open.last().is_some_and(|open| !open.object)
    }

    fn open(&mut self, object: bool) {
        self.too_deep = self.open.len() == DEEPEST_READ;
        self.takes += ALLOCATION;
        self.takes += if object {
            OBJECT_NODE
        } else {
            ARRAY_STARTS_WITH * ONE_VALUE
        };
        self.open.push(Open { object, held: 1 });
    }

    fn another(&mut self) {
        let Some(open) = self.open.last_mut() else {
            return;
        };
        let held = open.held;
        open.held += 1;
        if open.object {
            if held >= FIRST_NODE_HOLDS
                && (held - FIRST_NODE_HOLDS).is_multiple_of(EACH_NODE_AFTER_HOLDS)
            {
                self.takes += ALLOCATION + OBJECT_NODE;
            }
        } else if held >= ARRAY_STARTS_WITH && held.is_power_of_two() {
            self.takes += held * ONE_VALUE;
        }
    }
}

impl Write for Weight {
    fn write(&mut self, text: &[u8]) -> io::Result<usize> {
        self.add(text);
        Ok(text.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_weighed_by_what_it_holds() {
        let near = |text: &str, takes: u64| {
            let found = weight(text.as_bytes()) - text.len() as u64;
            assert!(
                found >= takes && found <= takes * 5 / 4 + 256,
                "{text:.40} came to {found}, not {takes}"
            );
        };
        near("0", 0);
        near("[]", 0);
        near(r#""a [ long { string, with \" marks""#, 55 + 31 * 18);
        near("[1,2]", 4 * 32);
        let many = |item: &str| format!("[{}]", vec![item; 1 << 12].join(","));
        near(&many("0"), 32 << 12);
        near(&many("[]"), (32 + 2048) << 12);
        near(&many("{}"), (32 + 2048) << 12);
        near(&many("null"), (32 + 512) << 12);
        near(&many("[0]"), (32 + 144) << 12);
        near(&many(r#"{"":0}"#), (32 + 760) << 12);
        assert_eq!(weight("[".repeat(1 << 12).as_bytes()), u64::MAX);
    }

    #[test]
    fn a_text_weighs_the_same_in_pieces() {
        let text = br#"[{"a":[],"b\"[{":[{},null,[1,2,3,4,5]]},"long enough","",{"n":null}]"#;
        for piece in 1..text.len() {
            let mut weight = Weight::default();
            text.chunks(piece).for_each(|text| weight.add(text));
            assert_eq!(weight.total(), super::weight(text), "in {piece}s");
        }
        let value: serde_json::Value = serde_json::from_slice(text).unwrap();
        assert_eq!(written(&value).unwrap(), weight(text));
    }

    #[test]
    fn no_text_takes_more_than_the_dearest() {
        let deep = [r#"{"":"#.repeat(100), "0".into(), "}".repeat(100)].concat();
        for item in [
            deep.as_str(),
            "0",
            "[]",
            "[0]",
            "{}",
            "null",
            r#""""#,
            r#""a""#,
            r#"{"":0}"#,
            r#"{"a":0}"#,
            r#"{"":[0]}"#,
            r#"{"":{"":0}}"#,
        ] {
            let text = format!("[{}]", vec![item; (1 << 12) + 1].join(","));
            let each = weight(text.as_bytes()) / text.len() as u64;
            assert!(
                each < NO_TEXT_TAKES_OVER_PER_BYTE,
                "{item} takes {each} a byte"
            );
        }
    }
}
