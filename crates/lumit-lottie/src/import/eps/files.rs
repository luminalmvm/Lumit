use std::rc::Rc;

use super::lexer::{space, unascii85, unhex};
use super::vm::{Halt, Step, Vm};

pub(super) enum File {
    Main { pos: usize },
    Data { bytes: Rc<[u8]>, pos: usize },
    Waiting { from: u32, filter: Filter },
    Null,
}

impl File {
    pub fn data(bytes: Vec<u8>) -> File {
        File::Data {
            bytes: bytes.into(),
            pos: 0,
        }
    }
}

#[derive(Clone)]
pub(super) enum Filter {
    Ascii85,
    AsciiHex,
    RunLength,
    UpTo { count: usize, mark: Vec<u8> },
    Unread,
}

impl Vm<'_> {
    pub(super) fn open(&mut self, file: File) -> Result<u32, Halt> {
        self.take(64)?;
        let id = u32::try_from(self.files.len()).map_err(|_| Halt::Err("limitcheck"))?;
        self.files.push(file);
        Ok(id)
    }

    fn rest(&self, file: u32) -> &[u8] {
        match self.files.get(file as usize) {
            Some(File::Main { pos }) => self.src.get(*pos..).unwrap_or_default(),
            Some(File::Data { bytes, pos }) => bytes.get(*pos..).unwrap_or_default(),
            _ => &[],
        }
    }

    fn advance(&mut self, file: u32, by: usize) {
        if let Some(File::Main { pos } | File::Data { pos, .. }) = self.files.get_mut(file as usize)
        {
            *pos = pos.saturating_add(by);
        }
    }

    pub(super) fn load(&mut self, file: u32) -> Step {
        let Some(File::Waiting { from, filter }) = self.files.get(file as usize) else {
            return Ok(());
        };
        let (from, filter) = (*from, filter.clone());
        self.deeper(|vm| vm.load(from))?;
        let rest = self.rest(from);
        let (len, made) = (rest.len(), decode(rest, &filter));
        let Some((bytes, used)) = made else {
            self.step(len as u64 / 16)?;
            return Err(Halt::Err("ioerror"));
        };
        self.step(used as u64 / 16)?;
        self.take(bytes.len())?;
        self.advance(from, used);
        if let Some(slot) = self.files.get_mut(file as usize) {
            *slot = File::data(bytes);
        }
        Ok(())
    }

    pub(super) fn read(&mut self, file: u32, most: usize) -> Result<Vec<u8>, Halt> {
        self.load(file)?;
        let rest = self.rest(file);
        let bytes = rest
            .get(..most.min(rest.len()))
            .unwrap_or_default()
            .to_vec();
        self.step(bytes.len() as u64 / 16)?;
        self.advance(file, bytes.len());
        Ok(bytes)
    }

    pub(super) fn skip(&mut self, file: u32, most: usize) -> Result<usize, Halt> {
        self.load(file)?;
        let n = self.rest(file).len().min(most);
        self.advance(file, n);
        Ok(n)
    }

    pub(super) fn read_hex(&mut self, file: u32, most: usize) -> Result<Vec<u8>, Halt> {
        self.load(file)?;
        let rest = self.rest(file);
        let (mut digits, mut used) = (0usize, 0usize);
        for c in rest {
            if digits >= most * 2 {
                break;
            }
            used += 1;
            digits += usize::from(c.is_ascii_hexdigit());
        }
        let bytes = unhex(rest.get(..used).unwrap_or_default());
        self.step(used as u64 / 16)?;
        self.advance(file, used);
        Ok(bytes)
    }

    pub(super) fn read_line(&mut self, file: u32) -> Result<Option<Vec<u8>>, Halt> {
        self.load(file)?;
        let rest = self.rest(file);
        let end = rest.iter().position(|c| matches!(c, 10 | 13));
        let line = rest.get(..end.unwrap_or(rest.len())).unwrap_or_default();
        let line = line.to_vec();
        let used = match end {
            Some(n) if rest.get(n..n + 2) == Some(b"\r\n") => n + 2,
            Some(n) => n + 1,
            None => rest.len(),
        };
        self.step(1 + used as u64 / 16)?;
        self.advance(file, used);
        Ok((end.is_some() || !line.is_empty()).then_some(line))
    }

    pub(super) fn skip_past(&mut self, file: u32, mark: &[u8]) -> Result<bool, Halt> {
        let rest = self.rest(file);
        let (at, len) = (find(rest, mark), rest.len());
        self.step(at.unwrap_or(len) as u64 / 16)?;
        self.advance(file, at.unwrap_or(0));
        Ok(at.is_some())
    }
}

pub(super) fn find(b: &[u8], mark: &[u8]) -> Option<usize> {
    b.windows(mark.len().max(1)).position(|w| w == mark)
}

fn decode(b: &[u8], filter: &Filter) -> Option<(Vec<u8>, usize)> {
    match filter {
        Filter::Ascii85 => {
            let end = find(b, b"~>");
            let inner = b.get(..end.unwrap_or(b.len()))?;
            let start = inner.iter().take_while(|c| space(**c)).count();
            let inner = inner.get(start..)?;
            let inner = inner.strip_prefix(b"<~").unwrap_or(inner);
            Some((unascii85(inner)?, end.map_or(b.len(), |e| e + 2)))
        }
        Filter::AsciiHex => {
            let end = b.iter().position(|c| *c == b'>');
            let inner = b.get(..end.unwrap_or(b.len()))?;
            Some((unhex(inner), end.map_or(b.len(), |e| e + 1)))
        }
        Filter::RunLength => {
            let mut out = Vec::new();
            let mut at = 0usize;
            while let Some(&n) = b.get(at) {
                at += 1;
                match n {
                    0..=127 => {
                        let len = usize::from(n) + 1;
                        out.extend_from_slice(b.get(at..at + len)?);
                        at += len;
                    }
                    128 => break,
                    129..=255 => {
                        let byte = *b.get(at)?;
                        out.resize(out.len() + 257 - usize::from(n), byte);
                        at += 1;
                    }
                }
                if out.len() > super::vm::LIMITS.bytes as usize {
                    return None;
                }
            }
            Some((out, at))
        }
        Filter::UpTo { count, mark } if mark.is_empty() => {
            let n = (*count).min(b.len());
            Some((b.get(..n)?.to_vec(), n))
        }
        Filter::UpTo { count, mark } => {
            let mut at = 0usize;
            let mut left = *count;
            loop {
                let Some(next) = find(b.get(at..)?, mark) else {
                    return Some((b.to_vec(), b.len()));
                };
                let (start, end) = (at + next, at + next + mark.len());
                if left == 0 {
                    return Some((b.get(..start)?.to_vec(), end));
                }
                left -= 1;
                if left == 0 {
                    return Some((b.get(..end)?.to_vec(), end));
                }
                at = end;
            }
        }
        Filter::Unread => {
            let mut at = 0usize;
            while let Some(next) = find(b.get(at..)?, b"%%End") {
                at += next;
                let after = b.get(at + 5..)?;
                let ends: [&[u8]; 4] = [b"Binary", b"Data", b"Image", b"Object"];
                if ends.iter().any(|e| after.starts_with(e)) {
                    return Some((Vec::new(), at));
                }
                at += 5;
            }
            Some((Vec::new(), b.len()))
        }
    }
}
