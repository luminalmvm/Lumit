use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Span {
    pub id: u32,
    pub at: u32,
    pub len: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Kind {
    Null,
    Mark,
    Int(i64),
    Real(f64),
    Bool(bool),
    Name(u32),
    Op(u16),
    Array(Span),
    Str(Span),
    Dict(u32),
    File(u32),
    Save(u32),
    State(u32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Obj {
    pub kind: Kind,
    pub exec: bool,
}

impl Obj {
    pub const NULL: Obj = Obj::of(Kind::Null);

    pub const fn of(kind: Kind) -> Obj {
        Obj { kind, exec: false }
    }

    pub const fn run(kind: Kind) -> Obj {
        Obj { kind, exec: true }
    }

    pub fn number(self) -> Option<f64> {
        match self.kind {
            Kind::Int(n) => Some(n as f64),
            Kind::Real(n) => Some(n),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Key {
    Name(u32),
    Number(u64),
    Bool(bool),
    Held(u8, u32, u32, u32),
}

pub(super) type Entries = BTreeMap<Key, Obj>;

#[derive(Default)]
pub(super) struct Arena {
    names: Vec<Rc<[u8]>>,
    ids: HashMap<Rc<[u8]>, u32>,
    arrays: Vec<Vec<Obj>>,
    strings: Vec<Vec<u8>>,
    dicts: Vec<Entries>,
}

fn next(len: usize) -> u32 {
    u32::try_from(len).unwrap_or(u32::MAX)
}

fn range(span: Span) -> std::ops::Range<usize> {
    let at = span.at as usize;
    at..at.saturating_add(span.len as usize)
}

impl Arena {
    pub fn name(&mut self, text: &[u8]) -> u32 {
        if let Some(id) = self.ids.get(text) {
            return *id;
        }
        let id = next(self.names.len());
        let text: Rc<[u8]> = text.into();
        self.names.push(Rc::clone(&text));
        self.ids.insert(text, id);
        id
    }

    pub fn names(&self) -> usize {
        self.names.len()
    }

    pub fn text(&self, name: u32) -> &[u8] {
        self.names.get(name as usize).map_or(&[], |n| n)
    }

    pub fn array(&mut self, items: Vec<Obj>) -> Span {
        let span = Span {
            id: next(self.arrays.len()),
            at: 0,
            len: next(items.len()),
        };
        self.arrays.push(items);
        span
    }

    pub fn string(&mut self, bytes: Vec<u8>) -> Span {
        let span = Span {
            id: next(self.strings.len()),
            at: 0,
            len: next(bytes.len()),
        };
        self.strings.push(bytes);
        span
    }

    pub fn dict(&mut self, entries: Entries) -> u32 {
        self.dicts.push(entries);
        next(self.dicts.len() - 1)
    }

    pub fn items(&self, span: Span) -> &[Obj] {
        self.arrays
            .get(span.id as usize)
            .and_then(|a| a.get(range(span)))
            .unwrap_or(&[])
    }

    pub fn items_mut(&mut self, span: Span) -> &mut [Obj] {
        self.arrays
            .get_mut(span.id as usize)
            .and_then(|a| a.get_mut(range(span)))
            .unwrap_or(&mut [])
    }

    pub fn bytes(&self, span: Span) -> &[u8] {
        self.strings
            .get(span.id as usize)
            .and_then(|s| s.get(range(span)))
            .unwrap_or(&[])
    }

    pub fn bytes_mut(&mut self, span: Span) -> &mut [u8] {
        self.strings
            .get_mut(span.id as usize)
            .and_then(|s| s.get_mut(range(span)))
            .unwrap_or(&mut [])
    }

    pub fn entries(&self, dict: u32) -> Option<&Entries> {
        self.dicts.get(dict as usize)
    }

    pub fn entries_mut(&mut self, dict: u32) -> Option<&mut Entries> {
        self.dicts.get_mut(dict as usize)
    }

    pub fn key(&mut self, obj: Obj) -> Option<Key> {
        Some(match obj.kind {
            Kind::Null => return None,
            Kind::Name(n) => Key::Name(n),
            Kind::Str(s) => {
                let text = self.bytes(s).to_vec();
                Key::Name(self.name(&text))
            }
            Kind::Int(n) => Key::Number((n as f64).to_bits()),
            Kind::Real(n) => Key::Number((n + 0.0).to_bits()),
            Kind::Bool(b) => Key::Bool(b),
            Kind::Mark => Key::Held(0, 0, 0, 0),
            Kind::Op(n) => Key::Held(1, u32::from(n), 0, 0),
            Kind::Array(s) => Key::Held(2, s.id, s.at, s.len),
            Kind::Dict(n) => Key::Held(3, n, 0, 0),
            Kind::File(n) => Key::Held(4, n, 0, 0),
            Kind::Save(n) => Key::Held(5, n, 0, 0),
            Kind::State(n) => Key::Held(6, n, 0, 0),
        })
    }

    pub fn unkey(key: Key) -> Obj {
        Obj::of(match key {
            Key::Name(n) => Kind::Name(n),
            Key::Number(bits) => {
                let n = f64::from_bits(bits);
                if n.fract() == 0.0 && n.abs() < 2_147_483_648.0 {
                    Kind::Int(n as i64)
                } else {
                    Kind::Real(n)
                }
            }
            Key::Bool(b) => Kind::Bool(b),
            Key::Held(1, n, ..) => Kind::Op(u16::try_from(n).unwrap_or(0)),
            Key::Held(2, id, at, len) => Kind::Array(Span { id, at, len }),
            Key::Held(3, n, ..) => Kind::Dict(n),
            Key::Held(4, n, ..) => Kind::File(n),
            Key::Held(5, n, ..) => Kind::Save(n),
            Key::Held(6, n, ..) => Kind::State(n),
            Key::Held(..) => Kind::Mark,
        })
    }
}
