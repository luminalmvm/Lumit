use std::rc::Rc;

use super::layer::{Clock, Edit, Held, Join, Layer, Link, Prop, Value, JOINS};
use crate::files::Reader;
use crate::SceneError;

const DEEPEST: usize = 256;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Token<'a> {
    Word(&'a str),
    Number(f64),
    Text(&'a str),
    Asset(&'a str),
    Path(&'a str),
    Mark(u8),
    End,
}

struct Text<'a, 'r, 'f> {
    r: &'r mut Reader<'f>,
    text: &'a str,
    at: usize,
    deep: usize,
    above: Vec<&'a str>,
    layer: Layer,
}

#[derive(Default)]
struct Entry {
    links: Vec<Link>,
    value: Option<Value>,
    pairs: Vec<(String, String)>,
}

#[derive(Default)]
struct Flat {
    whole: bool,
    long: bool,
    numbers: Vec<f64>,
    floats: Vec<f32>,
    ints: Vec<i32>,
    words: Vec<String>,
}

pub(super) fn read(r: &mut Reader, bytes: &[u8]) -> Result<Layer, SceneError> {
    r.take(bytes.len().saturating_mul(4))?;
    let text = String::from_utf8_lossy(bytes);
    let mut t = Text {
        r,
        text: &text,
        at: 0,
        deep: 0,
        above: Vec::new(),
        layer: Layer::new(),
    };
    if t.eat(b'(')? {
        while let Some((_, name, entry)) = t.entry()? {
            if name == "subLayers" {
                let under = entry.links.into_iter().map(|l| (l.asset, l.clock));
                t.layer.under = under.collect();
            } else if let Some(value) = &entry.value {
                t.layer.tell(name, value);
            }
        }
    }
    t.inside(0)?;
    if t.next()? != Token::End {
        return Err(t.odd());
    }
    Ok(t.layer)
}

impl<'a> Text<'a, '_, '_> {
    fn odd(&self) -> SceneError {
        let before = &self.text.as_bytes()[..self.at.min(self.text.len())];
        let line = before.iter().filter(|&&b| b == b'\n').count() + 1;
        self.r.fail(format!("line {line} doesn't make sense"))
    }

    fn until(&mut self, end: &str) -> Result<&'a str, SceneError> {
        let rest = &self.text[self.at..];
        let Some(size) = rest.find(end) else {
            return Err(self.odd());
        };
        self.at += size + end.len();
        Ok(&rest[..size])
    }

    fn quoted(&mut self, mark: &str) -> Result<&'a str, SceneError> {
        let from = self.at;
        loop {
            self.until(mark)?;
            let text = &self.text[from..self.at - mark.len()];
            let slashes = text.bytes().rev().take_while(|&b| b == b'\\').count();
            if slashes % 2 == 0 {
                return Ok(text);
            }
            self.r.step(0, slashes)?;
        }
    }

    fn next(&mut self) -> Result<Token<'a>, SceneError> {
        let bytes = self.text.as_bytes();
        loop {
            match bytes.get(self.at) {
                Some(b' ' | b'\t' | b'\r' | b'\n' | b',' | b';') => self.at += 1,
                Some(b'#') => {
                    let line = bytes[self.at..].iter().position(|&b| b == b'\n');
                    self.at = line.map_or(bytes.len(), |n| self.at + n);
                }
                _ => break,
            }
        }
        let rest = &self.text[self.at..];
        let run = |fits: fn(char) -> bool| rest.find(|c| !fits(c)).unwrap_or(rest.len());
        let Some(first) = rest.chars().next() else {
            return Ok(Token::End);
        };
        match first {
            '"' | '\'' => {
                let one = &rest[..1];
                let mark = if rest[1..].starts_with(&one.repeat(2)) {
                    &rest[..3]
                } else {
                    one
                };
                self.at += mark.len();
                Ok(Token::Text(self.quoted(mark)?))
            }
            '@' => {
                let mark = if rest.starts_with("@@@") { "@@@" } else { "@" };
                self.at += mark.len();
                Ok(Token::Asset(self.until(mark)?))
            }
            '<' => {
                self.at += 1;
                Ok(Token::Path(self.until(">")?))
            }
            '0'..='9' | '-' | '+' | '.' => {
                let size = run(|c| c.is_ascii_alphanumeric() || "+-.".contains(c));
                self.at += size;
                let number = rest[..size].parse();
                number.map(Token::Number).map_err(|_| self.odd())
            }
            _ if first.is_alphanumeric() || first == '_' => {
                let size = run(|c| c.is_alphanumeric() || "_:.|".contains(c));
                self.at += size;
                Ok(match &rest[..size] {
                    "inf" => Token::Number(f64::INFINITY),
                    "nan" => Token::Number(f64::NAN),
                    word => Token::Word(word),
                })
            }
            _ if first.is_ascii() => {
                self.at += 1;
                Ok(Token::Mark(first as u8))
            }
            _ => Err(self.odd()),
        }
    }

    fn peek(&mut self) -> Result<Token<'a>, SceneError> {
        let at = self.at;
        let token = self.next();
        self.at = at;
        token
    }

    fn eat(&mut self, mark: u8) -> Result<bool, SceneError> {
        let at = self.at;
        let found = self.next()? == Token::Mark(mark);
        if !found {
            self.at = at;
        }
        Ok(found)
    }

    fn need(&mut self, mark: u8) -> Result<(), SceneError> {
        match self.eat(mark)? {
            true => Ok(()),
            false => Err(self.odd()),
        }
    }

    fn word(&mut self) -> Result<&'a str, SceneError> {
        match self.next()? {
            Token::Word(word) | Token::Text(word) => Ok(word),
            _ => Err(self.odd()),
        }
    }

    fn deeper(&mut self) -> Result<(), SceneError> {
        self.deep += 1;
        self.r.step(1, 0)?;
        match self.deep > DEEPEST {
            true => Err(self.r.too_large()),
            false => Ok(()),
        }
    }

    fn edit(&mut self) -> Result<Edit, SceneError> {
        let at = self.at;
        let edit = match self.next()? {
            Token::Word("prepend") => Edit::First,
            Token::Word("append" | "add") => Edit::Last,
            Token::Word("delete") => Edit::Gone,
            Token::Word("reorder") => Edit::Order,
            _ => Edit::Whole,
        };
        if edit == Edit::Whole {
            self.at = at;
        }
        Ok(edit)
    }

    fn entry(&mut self) -> Result<Option<(Edit, &'a str, Entry)>, SceneError> {
        loop {
            if self.eat(b')')? {
                return Ok(None);
            }
            self.r.check()?;
            if let Token::Text(_) = self.peek()? {
                self.next()?;
                continue;
            }
            let edit = self.edit()?;
            let name = self.word()?;
            if !self.eat(b'=')? {
                continue;
            }
            return Ok(Some((edit, name, self.given()?)));
        }
    }

    fn given(&mut self) -> Result<Entry, SceneError> {
        let mut entry = Entry::default();
        let at = self.at;
        match self.next()? {
            Token::Asset(_) | Token::Path(_) => {
                self.at = at;
                entry.links.push(self.link()?);
            }
            Token::Mark(b'{') => entry.pairs = self.pairs()?,
            Token::Mark(b'[') if matches!(self.peek()?, Token::Asset(_) | Token::Path(_)) => {
                while !self.eat(b']')? {
                    entry.links.push(self.link()?);
                }
            }
            _ => {
                self.at = at;
                entry.value = self.value("")?;
            }
        }
        Ok(entry)
    }

    fn link(&mut self) -> Result<Link, SceneError> {
        self.r.take(160)?;
        let mut link = Link {
            asset: String::new(),
            path: String::new(),
            clock: Clock::default(),
        };
        let mut token = self.next()?;
        if let Token::Asset(asset) = token {
            link.asset = asset.into();
            token = match self.peek()? {
                Token::Path(_) => self.next()?,
                _ => Token::End,
            };
        }
        match token {
            Token::Path(path) => link.path = self.whole_path(path),
            Token::End if !link.asset.is_empty() => {}
            _ => return Err(self.odd()),
        }
        if self.eat(b'(')? {
            let (mut offset, mut scale) = (0.0, 1.0);
            while let Some((_, name, entry)) = self.entry()? {
                let number = entry.value.and_then(|v| v.numbers().first().copied());
                match (name, number) {
                    ("offset", Some(n)) => offset = n,
                    ("scale", Some(n)) => scale = n,
                    _ => {}
                }
            }
            link.clock = Clock::new(offset, scale);
        }
        Ok(link)
    }

    fn whole_path(&self, path: &str) -> String {
        if path.starts_with('/') || path.is_empty() {
            return path.into();
        }
        let mut names = self.above.clone();
        let mut last = "";
        for part in path.split('/') {
            match part {
                ".." => {
                    names.pop();
                }
                _ if part.starts_with('.') => last = part,
                _ => names.push(part),
            }
        }
        format!("/{}{last}", names.join("/"))
    }

    fn pairs(&mut self) -> Result<Vec<(String, String)>, SceneError> {
        self.deeper()?;
        let mut pairs = Vec::new();
        while !self.eat(b'}')? {
            self.word()?;
            if self.eat(b'[')? {
                self.need(b']')?;
            }
            let name = self.word()?;
            self.need(b'=')?;
            if self.eat(b'{')? {
                self.pairs()?;
            } else if let Some(Value::Words(words)) = self.value("")? {
                if let [word] = words.as_slice() {
                    self.r.take(64 + name.len() + word.len())?;
                    pairs.push((name.into(), word.clone()));
                }
            }
        }
        self.deep -= 1;
        Ok(pairs)
    }

    fn value(&mut self, kind: &str) -> Result<Option<Value>, SceneError> {
        let at = self.at;
        match self.next()? {
            Token::Word("None") => return Ok(Some(Value::Blocked)),
            Token::Mark(b'{') => {
                self.at = at + self.text[at..].find('{').unwrap_or(0) + 1;
                self.skip()?;
                return Ok(None);
            }
            _ => self.at = at,
        }
        let mut flat = Flat {
            whole: kind.starts_with("int") || kind.starts_with("uint"),
            long: self.peek()? == Token::Mark(b'['),
            ..Flat::default()
        };
        self.flatten(&mut flat)?;
        Ok(Some(
            if !flat.words.is_empty() || (flat.long && worded(kind)) {
                Value::Words(Rc::new(flat.words))
            } else if !flat.long {
                Value::Numbers(Rc::new(flat.numbers))
            } else if flat.whole {
                Value::Whole(Rc::new(flat.ints))
            } else {
                Value::Floats(Rc::new(flat.floats))
            },
        ))
    }

    fn flatten(&mut self, flat: &mut Flat) -> Result<(), SceneError> {
        let mut put = |n: f64| match (flat.long, flat.whole) {
            (true, true) => flat.ints.push(n as i32),
            (true, false) => flat.floats.push(n as f32),
            _ => flat.numbers.push(n),
        };
        match self.next()? {
            Token::Number(n) => put(n),
            Token::Mark(b'-') if self.peek()? == Token::Number(f64::INFINITY) => {
                self.next()?;
                put(f64::NEG_INFINITY);
            }
            Token::Word("true") => put(1.0),
            Token::Word("false") => put(0.0),
            Token::Text(word) => {
                self.r.take(32)?;
                flat.words.push(plain(word));
            }
            Token::Word(word) | Token::Asset(word) | Token::Path(word) => {
                self.r.take(32)?;
                flat.words.push(word.into());
            }
            Token::Mark(open @ (b'(' | b'[')) => {
                self.deep += 1;
                if self.deep > DEEPEST {
                    return Err(self.r.too_large());
                }
                let close = if open == b'(' { b')' } else { b']' };
                while !self.eat(close)? {
                    self.flatten(flat)?;
                }
                self.deep -= 1;
            }
            _ => return Err(self.odd()),
        }
        Ok(())
    }

    fn skip(&mut self) -> Result<(), SceneError> {
        let mut open = 1;
        while open > 0 {
            match self.next()? {
                Token::Mark(b'{' | b'(' | b'[') => open += 1,
                Token::Mark(b'}' | b')' | b']') => open -= 1,
                Token::End => return Err(self.odd()),
                _ => {}
            }
        }
        Ok(())
    }

    fn inside(&mut self, of: usize) -> Result<(), SceneError> {
        loop {
            let at = self.at;
            match self.next()? {
                Token::Word(kind @ ("def" | "over" | "class")) => self.prim(of, kind)?,
                Token::Word("variantSet") => {
                    let set = self.word()?;
                    self.need(b'=')?;
                    self.need(b'{')?;
                    while !self.eat(b'}')? {
                        let name = format!("{{{set}={}}}", self.word()?);
                        let made = self.layer.make(self.r, of, &name)?;
                        self.body(made)?;
                    }
                }
                Token::Mark(b'}') | Token::End => {
                    self.at = at;
                    return Ok(());
                }
                Token::Word(_) => {
                    self.at = at;
                    self.prop(of)?;
                }
                _ => return Err(self.odd()),
            }
        }
    }

    fn prim(&mut self, of: usize, how: &str) -> Result<(), SceneError> {
        let kind = match self.next()? {
            Token::Word(kind) => {
                self.r.take(kind.len())?;
                kind
            }
            Token::Text(name) => {
                self.at -= name.len() + 2;
                ""
            }
            _ => return Err(self.odd()),
        };
        let name = self.word()?;
        let made = self.layer.make(self.r, of, name)?;
        let spec = &mut self.layer.specs[made];
        spec.defined |= how != "over";
        spec.class |= how == "class";
        if !kind.is_empty() {
            spec.kind = kind.into();
        }
        self.above.push(name);
        self.body(made)?;
        self.above.pop();
        Ok(())
    }

    fn body(&mut self, made: usize) -> Result<(), SceneError> {
        self.deeper()?;
        self.layer.specs[made].given = true;
        if self.eat(b'(')? {
            while let Some((edit, name, entry)) = self.entry()? {
                let spec = &mut self.layer.specs[made];
                let join = match name {
                    "inherits" => Some(Join::Inherit),
                    "references" => Some(Join::Reference),
                    "payload" => Some(Join::Payload),
                    "specializes" => Some(Join::Specialise),
                    _ => None,
                };
                if let Some(k) = JOINS.iter().position(|j| Some(j.0) == join) {
                    spec.joins[k].add(edit, entry.links);
                } else if name == "variants" {
                    spec.chosen = entry.pairs;
                } else if name == "active" {
                    let on = entry.value.and_then(|v| v.numbers().first().copied());
                    spec.active = on.map(|on| on != 0.0);
                }
            }
        }
        self.need(b'{')?;
        self.inside(made)?;
        self.need(b'}')?;
        self.deep -= 1;
        Ok(())
    }

    fn prop(&mut self, of: usize) -> Result<(), SceneError> {
        self.r.check()?;
        let mut edit = Edit::Whole;
        let mut kind = "";
        while kind.is_empty() {
            match self.edit()? {
                Edit::Whole => {}
                found => edit = found,
            }
            kind = match self.word()? {
                "custom" | "uniform" | "varying" | "config" => "",
                kind => kind,
            };
        }
        if matches!(kind, "nameChildren" | "properties" | "rootPrims") {
            self.need(b'=')?;
            self.value("")?;
            return Ok(());
        }
        let long = self.eat(b'[')?;
        if long {
            self.need(b']')?;
        }
        let whole = self.word()?;
        let (name, part) = match whole.rsplit_once('.') {
            Some((name, part)) => (name, part),
            None => (whole, ""),
        };
        let mut found = Prop {
            kind: format!("{kind}{}", if long { "[]" } else { "" }),
            ..Prop::default()
        };
        if self.eat(b'=')? {
            match part {
                "timeSamples" => found.samples = self.samples(kind)?,
                "connect" => found.targets = Some(self.targets()?),
                "" if kind == "rel" => found.targets = Some(self.targets()?),
                "" | "default" => found.value = self.value(kind)?.map(Held::Ready),
                _ if self.eat(b'{')? => self.skip()?,
                _ => {
                    self.value("")?;
                }
            }
        }
        if self.eat(b'(')? {
            while let Some((_, name, entry)) = self.entry()? {
                match (name, entry.value) {
                    ("interpolation", Some(Value::Words(w))) => {
                        found.spread = w.first().cloned().unwrap_or_default();
                    }
                    ("elementSize", Some(value)) => {
                        found.each = value.whole().first().map_or(0, |&n| n.max(0) as usize);
                    }
                    _ => {}
                }
            }
        }
        if edit == Edit::Gone || edit == Edit::Order {
            return Ok(());
        }
        let kept = self.layer.prop(self.r, of, name)?;
        kept.kind = found.kind;
        kept.value = found.value.or(kept.value.take());
        if !found.samples.is_empty() {
            kept.samples = found.samples;
        }
        kept.targets = found.targets.or(kept.targets.take());
        if !found.spread.is_empty() {
            kept.spread = found.spread;
        }
        kept.each = found.each.max(kept.each);
        Ok(())
    }

    fn targets(&mut self) -> Result<Vec<String>, SceneError> {
        let mut targets = Vec::new();
        let many = self.eat(b'[')?;
        loop {
            match self.next()? {
                Token::Path(path) => {
                    self.r.take(64 + path.len())?;
                    targets.push(self.whole_path(path));
                }
                Token::Mark(b']') if many => return Ok(targets),
                Token::Word("None") if !many => return Ok(targets),
                _ => return Err(self.odd()),
            }
            if !many {
                return Ok(targets);
            }
        }
    }

    fn samples(&mut self, kind: &str) -> Result<Vec<(f64, Held)>, SceneError> {
        self.need(b'{')?;
        let mut samples = Vec::new();
        while !self.eat(b'}')? {
            self.r.take(64)?;
            let Token::Number(time) = self.next()? else {
                return Err(self.odd());
            };
            self.need(b':')?;
            if let Some(value) = self.value(kind)? {
                samples.push((time, Held::Ready(value)));
            }
        }
        samples.retain(|s| s.0.is_finite());
        samples.sort_by(|a, b| a.0.total_cmp(&b.0));
        Ok(samples)
    }
}

fn worded(kind: &str) -> bool {
    matches!(kind, "string" | "token" | "asset")
}

fn plain(text: &str) -> String {
    if !text.contains('\\') {
        return text.into();
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match (c, if c == '\\' { chars.next() } else { None }) {
            (_, Some('n')) => out.push('\n'),
            (_, Some('t')) => out.push('\t'),
            (_, Some(other)) => out.push(other),
            _ => out.push(c),
        }
    }
    out
}
