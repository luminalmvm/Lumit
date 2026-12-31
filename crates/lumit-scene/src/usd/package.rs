use std::collections::HashMap;
use std::ops::{Deref, Range};
use std::rc::Rc;

use crate::files::Reader;
use crate::SceneError;

pub(super) const MAGIC: &[u8] = b"PK\x03\x04";
const END: &[u8] = b"PK\x05\x06";
const ENTRY: &[u8] = b"PK\x01\x02";
const END_SIZE: usize = 22;

#[derive(Clone, Default)]
pub(super) struct Bytes {
    all: Rc<Vec<u8>>,
    range: Range<usize>,
}

impl Deref for Bytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        self.all.get(self.range.clone()).unwrap_or_default()
    }
}

impl From<Vec<u8>> for Bytes {
    fn from(all: Vec<u8>) -> Self {
        Self {
            range: 0..all.len(),
            all: Rc::new(all),
        }
    }
}

pub(super) struct Package {
    bytes: Bytes,
    first: Option<String>,
    files: HashMap<String, Range<usize>>,
}

impl Package {
    pub fn open(r: &mut Reader, bytes: Bytes) -> Result<Self, SceneError> {
        let (mut first, mut files) = (None, HashMap::new());
        let half = |at: usize| {
            let found = bytes.get(at..at.checked_add(2)?)?;
            Some(usize::from(u16::from_le_bytes(found.try_into().ok()?)))
        };
        let word = |at: usize| Some(half(at)? | half(at + 2)? << 16);
        let last = bytes.len().saturating_sub(END_SIZE);
        let earliest = last.saturating_sub(usize::from(u16::MAX));
        let end = (earliest..=last)
            .rev()
            .find(|&at| bytes[at..].starts_with(END));
        let Some((count, mut at)) = end.and_then(|end| Some((half(end + 10)?, word(end + 16)?)))
        else {
            return Err(r.fail("the file is damaged"));
        };
        for _ in 0..count {
            let entry = || {
                let signed = bytes.get(at..at.checked_add(4)?)? == ENTRY;
                let stored = half(at + 10)? == 0;
                let (size, name) = (word(at + 24)?, half(at + 28)?);
                let next = at + 46 + name + half(at + 30)? + half(at + 32)?;
                let name = bytes.get(at + 46..at + 46 + name)?;
                let local = word(at + 42)?;
                let from = local + 30 + half(local + 26)? + half(local + 28)?;
                let range = from..from + size;
                signed.then_some((next, name, range, stored))
            };
            let Some((next, name, range, stored)) = entry() else {
                return Err(r.fail("the file is damaged"));
            };
            r.step(1, 0)?;
            r.take(128 + name.len() * 2)?;
            if stored && bytes.get(range.clone()).is_some() {
                let name = String::from_utf8_lossy(name).into_owned();
                first.get_or_insert_with(|| name.clone());
                files.entry(name).or_insert(range);
            }
            at = next;
        }
        Ok(Self {
            bytes,
            first,
            files,
        })
    }

    pub fn first(&self) -> Option<&str> {
        self.first.as_deref()
    }

    pub fn find(&self, beside: &str, named: &str) -> Option<(&str, Bytes)> {
        let folder = beside.rsplit_once('/').map_or("", |b| b.0);
        let from = |folder: &str| {
            let mut parts: Vec<&str> = Vec::new();
            for part in folder.split('/').chain(named.split(['/', '\\'])) {
                match part {
                    "" | "." => {}
                    ".." => {
                        parts.pop();
                    }
                    part => parts.push(part),
                }
            }
            parts.join("/")
        };
        let mut found = [from(folder), from("")].into_iter();
        let (name, range) = found.find_map(|n| self.files.get_key_value(&n))?;
        let bytes = Bytes {
            all: self.bytes.all.clone(),
            range: self.bytes.range.start + range.start..self.bytes.range.start + range.end,
        };
        Some((name, bytes))
    }
}
