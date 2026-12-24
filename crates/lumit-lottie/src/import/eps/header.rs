use super::lexer::number;
use super::object::{Kind, Obj};

const BINARY: [u8; 4] = [0xC5, 0xD0, 0xD3, 0xC6];

pub(super) fn postscript(bytes: &[u8]) -> Option<&[u8]> {
    if bytes.starts_with(&BINARY) {
        let word = |at: usize| {
            let b = bytes.get(at..at + 4)?.try_into().ok()?;
            usize::try_from(u32::from_le_bytes(b)).ok()
        };
        let (from, len) = (word(4)?, word(8)?);
        let end = from.checked_add(len)?.min(bytes.len());
        return bytes.get(from..end).filter(|b| b.starts_with(b"%!"));
    }
    let start = bytes.iter().take(64).position(|b| !matches!(b, 0..=32))?;
    bytes.get(start..).filter(|b| b.starts_with(b"%!"))
}

fn lines(b: &[u8]) -> impl DoubleEndedIterator<Item = &[u8]> {
    b.split(|c| matches!(c, 10 | 13))
}

pub(super) fn bounds(src: &[u8]) -> Option<[f64; 4]> {
    let read = |line: &[u8]| {
        let line = line.strip_prefix(b"%%BoundingBox:")?;
        let mut words = line
            .split(|c| c.is_ascii_whitespace())
            .filter(|w| !w.is_empty())
            .map(|w| number(w).and_then(|n| Obj::of(n).number()));
        let mut next = || words.next().flatten();
        let b = [next()?, next()?, next()?, next()?];
        (b[2] > b[0] && b[3] > b[1]).then_some(b)
    };
    let head = src.get(..src.len().min(1 << 16)).unwrap_or_default();
    let tail = src.get(src.len().saturating_sub(1 << 14)..);
    lines(head)
        .find_map(read)
        .or_else(|| lines(tail.unwrap_or_default()).rev().find_map(read))
}

pub(super) fn layer_name(head: &[u8]) -> Option<String> {
    let line = lines(head).find(|l| l.trim_ascii_end().ends_with(b" Ln"))?;
    let open = line.iter().position(|c| *c == b'(')?;
    let close = line.iter().rposition(|c| *c == b')')?;
    let name = String::from_utf8_lossy(line.get(open + 1..close)?).into_owned();
    (!name.trim().is_empty()).then_some(name)
}

pub(super) fn name_of(kind: Kind) -> &'static str {
    match kind {
        Kind::Null => "nulltype",
        Kind::Mark => "marktype",
        Kind::Int(_) => "integertype",
        Kind::Real(_) => "realtype",
        Kind::Bool(_) => "booleantype",
        Kind::Name(_) => "nametype",
        Kind::Op(_) => "operatortype",
        Kind::Array(_) => "arraytype",
        Kind::Str(_) => "stringtype",
        Kind::Dict(_) => "dicttype",
        Kind::File(_) => "filetype",
        Kind::Save(_) => "savetype",
        Kind::State(_) => "gstatetype",
    }
}
