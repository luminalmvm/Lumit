use super::files::find;
use super::object::{Kind, Obj};
use super::vm::{Halt, Vm};

const NESTED: usize = 256;

pub(super) fn space(b: u8) -> bool {
    matches!(b, 0 | 9 | 10 | 12 | 13 | 32)
}

fn special(b: u8) -> bool {
    matches!(
        b,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

fn regular(b: &[u8], from: usize) -> usize {
    let rest = b.get(from..).unwrap_or_default();
    from + rest
        .iter()
        .position(|c| space(*c) || special(*c))
        .unwrap_or(rest.len())
}

fn after(b: &[u8], end: usize) -> usize {
    match b.get(end) {
        Some(13) if b.get(end + 1) == Some(&10) => end + 2,
        Some(c) if space(*c) => end + 1,
        _ => end,
    }
}

fn hex(b: u8) -> Option<u8> {
    char::from(b).to_digit(16).map(|d| d as u8)
}

pub(super) fn unhex(b: &[u8]) -> Vec<u8> {
    let digits: Vec<u8> = b.iter().filter_map(|c| hex(*c)).collect();
    digits
        .chunks(2)
        .map(|pair| pair.first().map_or(0, |a| a << 4) | pair.get(1).copied().unwrap_or(0))
        .collect()
}

pub(super) fn unascii85(b: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(b.len() / 5 * 4 + 4);
    let (mut group, mut held) = (0u32, 0usize);
    for &c in b.iter().filter(|c| !space(**c)) {
        match c {
            b'z' if held == 0 => out.extend_from_slice(&[0; 4]),
            b'!'..=b'u' => {
                group = group.wrapping_mul(85).wrapping_add(u32::from(c - b'!'));
                held += 1;
                if held == 5 {
                    out.extend_from_slice(&group.to_be_bytes());
                    (group, held) = (0, 0);
                }
            }
            _ => return None,
        }
    }
    if held > 0 {
        for _ in held..5 {
            group = group.wrapping_mul(85).wrapping_add(84);
        }
        out.extend(group.to_be_bytes().iter().take(held - 1));
    }
    Some(out)
}

pub(super) fn number(text: &[u8]) -> Option<Kind> {
    let first = *text.first()?;
    if !(first.is_ascii_digit() || matches!(first, b'+' | b'-' | b'.')) {
        return None;
    }
    let text = std::str::from_utf8(text).ok()?;
    if let Some((base, digits)) = text.split_once('#') {
        let base = base.parse::<u32>().ok().filter(|b| (2..=36).contains(b))?;
        let n = u32::from_str_radix(digits, base).ok()?;
        return Some(Kind::Int(i64::from(n as i32)));
    }
    let plain = |c: u8| c.is_ascii_digit() || matches!(c, b'+' | b'-' | b'.' | b'e' | b'E');
    if !text.bytes().all(plain) {
        return None;
    }
    if let Ok(n) = text.parse::<i32>() {
        return Some(Kind::Int(i64::from(n)));
    }
    let n = text.parse::<f64>().ok()?;
    n.is_finite().then_some(Kind::Real(n))
}

fn text(b: &[u8], pos: &mut usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut open = 1usize;
    loop {
        let c = *b.get(*pos)?;
        *pos += 1;
        match c {
            b'(' => open += 1,
            b')' => {
                open -= 1;
                if open == 0 {
                    return Some(out);
                }
            }
            b'\\' => {
                let c = *b.get(*pos)?;
                *pos += 1;
                match c {
                    b'n' => out.push(b'\n'),
                    b'r' => out.push(b'\r'),
                    b't' => out.push(b'\t'),
                    b'b' => out.push(8),
                    b'f' => out.push(12),
                    b'\r' => {
                        if b.get(*pos) == Some(&b'\n') {
                            *pos += 1;
                        }
                    }
                    b'\n' => {}
                    b'0'..=b'7' => {
                        let mut n = u32::from(c - b'0');
                        for _ in 0..2 {
                            match b.get(*pos) {
                                Some(d @ b'0'..=b'7') => {
                                    n = n * 8 + u32::from(d - b'0');
                                    *pos += 1;
                                }
                                _ => break,
                            }
                        }
                        out.push(n as u8);
                    }
                    other => out.push(other),
                }
                continue;
            }
            b'\r' => {
                if b.get(*pos) == Some(&b'\n') {
                    *pos += 1;
                }
                out.push(b'\n');
                continue;
            }
            _ => {}
        }
        out.push(c);
    }
}

impl Vm<'_> {
    pub(super) fn token(
        &mut self,
        b: &[u8],
        pos: &mut usize,
        main: bool,
    ) -> Result<Option<Obj>, Halt> {
        let bad = Halt::Err("syntaxerror");
        let mut open: Vec<Vec<Obj>> = Vec::new();
        loop {
            let Some(&c) = b.get(*pos) else {
                return if open.is_empty() { Ok(None) } else { Err(bad) };
            };
            let from = *pos;
            *pos += 1;
            if space(c) {
                continue;
            }
            let made = match c {
                b'%' => {
                    let rest = b.get(from..).unwrap_or_default();
                    let len = rest.iter().position(|c| matches!(c, 10 | 12 | 13));
                    let line = rest.get(..len.unwrap_or(rest.len())).unwrap_or_default();
                    *pos = from + line.len();
                    self.step(1 + line.len() as u64 / 64)?;
                    let starts = from == 0 || matches!(b.get(from - 1), Some(10 | 13));
                    if main && starts {
                        self.comment(b, line, pos)?;
                    }
                    continue;
                }
                b'(' => {
                    let Some(bytes) = text(b, pos) else {
                        return Err(bad);
                    };
                    Obj::of(self.new_string(bytes)?)
                }
                b'<' if b.get(*pos) == Some(&b'<') => {
                    *pos += 1;
                    Obj::run(Kind::Name(self.arena.name(b"<<")))
                }
                b'<' => {
                    let tilde = b.get(*pos) == Some(&b'~');
                    let rest = b.get(*pos..).unwrap_or_default();
                    let len = match tilde {
                        true => find(rest.get(1..).unwrap_or_default(), b"~>").map(|n| n + 2),
                        false => rest.iter().position(|c| *c == b'>'),
                    };
                    let Some(len) = len else {
                        self.step(rest.len() as u64 / 64)?;
                        return Err(bad);
                    };
                    *pos += len + 1;
                    let inner = rest.get(..len).unwrap_or_default();
                    let bytes = if tilde {
                        let inner = inner.strip_prefix(b"~").unwrap_or(inner);
                        unascii85(inner.strip_suffix(b"~").unwrap_or(inner))
                    } else {
                        Some(unhex(inner))
                    };
                    let Some(bytes) = bytes else {
                        return Err(bad);
                    };
                    Obj::of(self.new_string(bytes)?)
                }
                b'>' => {
                    if b.get(*pos) != Some(&b'>') {
                        return Err(bad);
                    }
                    *pos += 1;
                    Obj::run(Kind::Name(self.arena.name(b">>")))
                }
                b'[' => Obj::run(Kind::Name(self.arena.name(b"["))),
                b']' => Obj::run(Kind::Name(self.arena.name(b"]"))),
                b'{' => {
                    if open.len() >= NESTED {
                        return Err(Halt::Err("limitcheck"));
                    }
                    open.push(Vec::new());
                    continue;
                }
                b'}' => match open.pop() {
                    Some(items) => Obj::run(self.new_array(items)?),
                    None => return Err(bad),
                },
                b')' => return Err(bad),
                b'/' => {
                    let now = b.get(*pos) == Some(&b'/');
                    *pos += usize::from(now);
                    let end = regular(b, *pos);
                    let name = self.new_name(b.get(*pos..end).unwrap_or_default())?;
                    *pos = after(b, end);
                    if now {
                        self.lookup(name).ok_or(Halt::Err("undefined"))?
                    } else {
                        Obj::of(Kind::Name(name))
                    }
                }
                _ => {
                    let end = regular(b, *pos);
                    let word = b.get(from..end).unwrap_or_default();
                    *pos = after(b, end);
                    match number(word) {
                        Some(n) => Obj::of(n),
                        None => Obj::run(Kind::Name(self.new_name(word)?)),
                    }
                }
            };
            self.step(1 + (*pos - from) as u64 / 64)?;
            match open.last_mut() {
                Some(items) => items.push(made),
                None => return Ok(Some(made)),
            }
        }
    }
}
