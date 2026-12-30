use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use lumit_ingress::{Budget, IngressError, Limits};

use super::art::Art;
use super::files::{find, File};
use super::object::{Arena, Entries, Key, Kind, Obj, Span};
use super::ops;
use super::state::{Saved, State};
use crate::LottieError;

pub(super) const LIMITS: Limits = Limits {
    bytes: 256 << 20,
    items: 200_000,
    depth: 200,
    work: if cfg!(test) { 4_000_000 } else { 40_000_000 },
};

const STACK: usize = 65_535;
const OPERANDS: usize = 8;
const DICTS: usize = 256;
const TOLD: usize = 24;
const LISTEN: u64 = 1 << 14;

pub(super) enum Halt {
    Exit,
    Stop,
    Quit,
    Err(&'static str),
    Fail(LottieError),
}

impl From<IngressError> for Halt {
    fn from(e: IngressError) -> Self {
        Halt::Fail(e.into())
    }
}

pub(super) type Step = Result<(), Halt>;
pub(super) type Op = fn(&mut Vm<'_>) -> Step;

pub(super) struct Vm<'a> {
    pub src: &'a [u8],
    pub arena: Arena,
    pub stack: Vec<Obj>,
    pub dicts: Vec<u32>,
    pub system: u32,
    pub user: u32,
    pub errors: u32,
    pub fonts: u32,
    pub files: Vec<File>,
    pub running: Vec<u32>,
    pub resources: BTreeMap<(Key, Key), Obj>,
    pub gs: State,
    pub saved: Vec<Saved>,
    pub kept: Vec<Rc<State>>,
    pub patterns: Vec<super::shading::Pattern>,
    pub art: Art,
    pub page: [f64; 4],
    pub left_out: BTreeSet<String>,
    pub approximated: BTreeSet<String>,
    pub random: u32,
    pub guarded: u32,
    pub paged: bool,
    pub put_back: bool,
    pub culprit: Option<u16>,
    nested: u32,
    trailer: bool,
    ended: bool,
    depth: u32,
    within: u32,
    since: u64,
    held: u64,
    budget: Budget,
    carry_on: &'a mut dyn FnMut(f64) -> bool,
}

impl<'a> Vm<'a> {
    pub fn new(src: &'a [u8], page: [f64; 4], carry_on: &'a mut dyn FnMut(f64) -> bool) -> Self {
        let mut arena = Arena::default();
        let system = arena.dict(Entries::new());
        let global = arena.dict(Entries::new());
        let user = arena.dict(Entries::new());
        let errors = arena.dict(Entries::new());
        let fonts = arena.dict(Entries::new());
        let mut vm = Vm {
            src,
            arena,
            stack: Vec::new(),
            dicts: vec![system, global, user],
            system,
            user,
            errors,
            fonts,
            files: vec![File::Main { pos: 0 }, File::Null],
            running: Vec::new(),
            resources: BTreeMap::new(),
            gs: State::new(),
            saved: Vec::new(),
            kept: Vec::new(),
            patterns: Vec::new(),
            art: Art::default(),
            page,
            left_out: BTreeSet::new(),
            approximated: BTreeSet::new(),
            random: 1,
            guarded: 0,
            paged: false,
            put_back: false,
            culprit: None,
            nested: 0,
            trailer: false,
            ended: false,
            depth: 0,
            within: 0,
            since: 0,
            held: 0,
            budget: Budget::new(LIMITS),
            carry_on,
        };
        ops::install(&mut vm, global);
        vm
    }

    pub fn draw(&mut self) -> Result<(), LottieError> {
        loop {
            let base = self.depth;
            let halt = self.run_file(0);
            self.depth = base;
            self.running.clear();
            let error = match halt {
                Ok(()) | Err(Halt::Quit) => return Ok(()),
                Err(Halt::Exit) => continue,
                Err(Halt::Fail(e)) => return Err(e),
                Err(Halt::Stop) => String::from("stop"),
                Err(Halt::Err(name)) => match self.culprit {
                    Some(op) => format!("{name} in {}", ops::name(op)),
                    None => name.to_owned(),
                },
            };
            if self.trailer {
                return Ok(());
            }
            if self.art.is_empty() {
                return Err(LottieError::BadEps(error));
            }
            self.left_out
                .insert(format!("The drawing after a PostScript {error}"));
            return Ok(());
        }
    }

    pub fn step(&mut self, n: u64) -> Step {
        self.budget.take_work(n)?;
        self.since += n;
        if self.since >= LISTEN {
            self.since = 0;
            let pos = match self.files.first() {
                Some(File::Main { pos }) => *pos,
                _ => 0,
            };
            if !(self.carry_on)(pos as f64 / self.src.len().max(1) as f64) {
                return Err(Halt::Fail(LottieError::Cancelled));
            }
        }
        Ok(())
    }

    pub fn take(&mut self, bytes: usize) -> Step {
        self.budget.take_bytes(bytes as u64)?;
        Ok(())
    }

    pub fn holding(&mut self, bytes: usize, run: impl FnOnce(&mut Self) -> Step) -> Step {
        let (before, limit) = (self.held, LIMITS.bytes);
        let needed = before.saturating_add(bytes as u64);
        if needed > limit {
            return Err(IngressError::Bytes { needed, limit }.into());
        }
        self.held = needed;
        let done = run(self);
        self.held = before;
        done
    }

    pub fn take_item(&mut self) -> Step {
        self.budget.take_items(1)?;
        Ok(())
    }

    pub fn tell_left_out(&mut self, name: &str) {
        if self.left_out.len() < TOLD {
            self.left_out.insert(name.to_owned());
        }
    }

    pub fn tell_approximated(&mut self, name: &str) {
        if self.approximated.len() < TOLD {
            self.approximated.insert(name.to_owned());
        }
    }

    pub fn new_name(&mut self, text: &[u8]) -> Result<u32, Halt> {
        let known = self.arena.names();
        let name = self.arena.name(text);
        if self.arena.names() > known {
            self.take(text.len() + 64)?;
        }
        Ok(name)
    }

    pub fn key(&mut self, obj: Obj) -> Result<Key, Halt> {
        if let Kind::Str(s) = obj.kind {
            let text = self.arena.bytes(s).to_vec();
            self.step(text.len() as u64 / 16)?;
            return Ok(Key::Name(self.new_name(&text)?));
        }
        self.arena.key(obj).ok_or(Halt::Err("typecheck"))
    }

    pub fn new_string(&mut self, bytes: Vec<u8>) -> Result<Kind, Halt> {
        self.take(bytes.len() + 24)?;
        Ok(Kind::Str(self.arena.string(bytes)))
    }

    pub fn new_array(&mut self, items: Vec<Obj>) -> Result<Kind, Halt> {
        self.take(std::mem::size_of_val(items.as_slice()) + 24)?;
        Ok(Kind::Array(self.arena.array(items)))
    }

    pub fn new_dict(&mut self, entries: Entries) -> Result<Kind, Halt> {
        self.take(entries.len() * 80 + 64)?;
        Ok(Kind::Dict(self.arena.dict(entries)))
    }

    pub fn numbers(&mut self, numbers: &[f64]) -> Result<Kind, Halt> {
        self.new_array(numbers.iter().map(|n| Obj::of(Kind::Real(*n))).collect())
    }

    pub fn put(&mut self, dict: u32, key: Obj, value: Obj) -> Step {
        let key = self.key(key)?;
        let entries = self
            .arena
            .entries_mut(dict)
            .ok_or(Halt::Err("invalidaccess"))?;
        if entries.insert(key, value).is_none() {
            self.take(80)?;
        }
        Ok(())
    }

    pub fn put_named(&mut self, dict: u32, name: &str, value: Kind) -> Step {
        let name = self.new_name(name.as_bytes())?;
        self.put(dict, Obj::of(Kind::Name(name)), Obj::of(value))
    }

    pub fn get(&mut self, dict: u32, name: &str) -> Option<Obj> {
        let key = Key::Name(self.arena.name(name.as_bytes()));
        self.arena.entries(dict)?.get(&key).copied()
    }

    pub fn lookup(&self, name: u32) -> Option<Obj> {
        let key = Key::Name(name);
        self.dicts
            .iter()
            .rev()
            .find_map(|d| self.arena.entries(*d)?.get(&key).copied())
    }

    pub fn push(&mut self, obj: Obj) -> Step {
        if self.stack.len() >= STACK {
            return Err(Halt::Err("stackoverflow"));
        }
        self.stack.push(obj);
        Ok(())
    }

    pub fn push_kind(&mut self, kind: Kind) -> Step {
        self.push(Obj::of(kind))
    }

    pub fn push_real(&mut self, n: f64) -> Step {
        if !n.is_finite() {
            return Err(Halt::Err("undefinedresult"));
        }
        self.push_kind(Kind::Real(n))
    }

    pub fn push_int(&mut self, n: i64) -> Step {
        if i32::try_from(n).is_ok() {
            self.push_kind(Kind::Int(n))
        } else {
            self.push_real(n as f64)
        }
    }

    pub fn pop(&mut self) -> Result<Obj, Halt> {
        self.stack.pop().ok_or(Halt::Err("stackunderflow"))
    }

    pub fn need(&self, n: usize) -> Step {
        if self.stack.len() < n {
            return Err(Halt::Err("stackunderflow"));
        }
        Ok(())
    }

    pub fn pop_number(&mut self) -> Result<f64, Halt> {
        self.pop()?.number().ok_or(Halt::Err("typecheck"))
    }

    pub fn pop_numbers<const N: usize>(&mut self) -> Result<[f64; N], Halt> {
        self.need(N)?;
        let mut out = [0.0; N];
        for slot in out.iter_mut().rev() {
            *slot = self.pop_number()?;
        }
        Ok(out)
    }

    pub fn pop_int(&mut self) -> Result<i64, Halt> {
        match self.pop()?.kind {
            Kind::Int(n) => Ok(n),
            Kind::Real(n) if n.fract() == 0.0 => Ok(n as i64),
            _ => Err(Halt::Err("typecheck")),
        }
    }

    pub fn pop_size(&mut self) -> Result<usize, Halt> {
        usize::try_from(self.pop_int()?).map_err(|_| Halt::Err("rangecheck"))
    }

    pub fn pop_bool(&mut self) -> Result<bool, Halt> {
        match self.pop()?.kind {
            Kind::Bool(b) => Ok(b),
            _ => Err(Halt::Err("typecheck")),
        }
    }

    pub fn pop_dict(&mut self) -> Result<u32, Halt> {
        match self.pop()?.kind {
            Kind::Dict(d) => Ok(d),
            _ => Err(Halt::Err("typecheck")),
        }
    }

    pub fn pop_array(&mut self) -> Result<Span, Halt> {
        match self.pop()?.kind {
            Kind::Array(s) => Ok(s),
            _ => Err(Halt::Err("typecheck")),
        }
    }

    pub fn pop_string(&mut self) -> Result<Span, Halt> {
        match self.pop()?.kind {
            Kind::Str(s) => Ok(s),
            _ => Err(Halt::Err("typecheck")),
        }
    }

    pub fn pop_file(&mut self) -> Result<u32, Halt> {
        match self.pop()?.kind {
            Kind::File(f) => Ok(f),
            _ => Err(Halt::Err("typecheck")),
        }
    }

    pub fn list(&mut self, span: Span) -> Result<Vec<f64>, Halt> {
        self.step(u64::from(span.len) / 8)?;
        self.arena
            .items(span)
            .iter()
            .map(|o| o.number().ok_or(Halt::Err("typecheck")))
            .collect()
    }

    pub fn deeper<T>(&mut self, run: impl FnOnce(&mut Self) -> Result<T, Halt>) -> Result<T, Halt> {
        if self.depth >= LIMITS.depth {
            return Err(Halt::Err("execstackoverflow"));
        }
        self.depth += 1;
        let done = run(self);
        self.depth -= 1;
        done
    }

    pub fn exec(&mut self, obj: Obj) -> Step {
        if !obj.exec {
            return self.push(obj);
        }
        match obj.kind {
            Kind::Name(name) => match self.lookup(name) {
                Some(value) if value.exec => self.deeper(|vm| vm.exec(value)),
                Some(value) => self.push(value),
                None => self.undefined(name),
            },
            Kind::Op(op) => {
                self.step(1)?;
                self.operate(op)
            }
            Kind::Array(span) => self.deeper(|vm| vm.call(span)),
            Kind::Str(span) => {
                let bytes = self.arena.bytes(span).to_vec();
                self.step(bytes.len() as u64 / 16)?;
                self.take(bytes.len())?;
                let file = self.open(File::data(bytes))?;
                self.deeper(|vm| vm.run_file(file))
            }
            Kind::File(file) => self.deeper(|vm| vm.run_file(file)),
            Kind::Null => Ok(()),
            _ => self.push(Obj::of(obj.kind)),
        }
    }

    fn operate(&mut self, op: u16) -> Step {
        if self.within > LIMITS.depth {
            return Err(Halt::Err("execstackoverflow"));
        }
        let from = self.stack.len().saturating_sub(OPERANDS);
        let mut held = [Obj::NULL; OPERANDS];
        let count = self.stack.len() - from;
        for (slot, obj) in held.iter_mut().zip(self.stack.iter().skip(from)) {
            *slot = *obj;
        }
        self.within += 1;
        let done = ops::find(op)(self);
        self.within -= 1;
        if matches!(done, Err(Halt::Err(_))) && !self.put_back {
            self.put_back = true;
            self.culprit = Some(op);
            if self.stack.len() >= from {
                self.stack.truncate(from);
                self.stack.extend(held.iter().take(count));
            }
        }
        done
    }

    fn call(&mut self, span: Span) -> Step {
        for i in 0..span.len as usize {
            self.step(1)?;
            let Some(obj) = self.arena.items(span).get(i).copied() else {
                break;
            };
            match obj.kind {
                Kind::Array(_) => self.push(obj)?,
                _ => self.exec(obj)?,
            }
        }
        Ok(())
    }

    fn undefined(&mut self, name: u32) -> Step {
        if self.guarded > 0 {
            self.put_back = true;
            return Err(Halt::Err("undefined"));
        }
        let text = self.arena.text(name);
        let text: String = String::from_utf8_lossy(text.get(..256).unwrap_or(text))
            .chars()
            .filter(|c| !c.is_control())
            .take(40)
            .collect();
        self.tell_left_out(&text);
        Ok(())
    }

    pub fn run_file(&mut self, file: u32) -> Step {
        self.running.push(file);
        let mut done = Ok(());
        while done.is_ok() {
            done = match self.next_token(file) {
                Ok(None) => break,
                Ok(Some(obj)) if matches!(obj.kind, Kind::Array(_)) => self.push(obj),
                Ok(Some(obj)) => self.exec(obj),
                Err(halt) => Err(halt),
            };
        }
        self.running.pop();
        done
    }

    pub fn next_token(&mut self, file: u32) -> Result<Option<Obj>, Halt> {
        self.load(file)?;
        match self.files.get(file as usize) {
            Some(File::Main { pos }) => {
                if self.ended {
                    return Ok(None);
                }
                let (src, mut at) = (self.src, *pos);
                let made = self.token(src, &mut at, true);
                if let Some(File::Main { pos }) = self.files.first_mut() {
                    *pos = at;
                }
                made
            }
            Some(File::Data { bytes, pos }) => {
                let (bytes, mut at) = (Rc::clone(bytes), *pos);
                let made = self.token(&bytes, &mut at, false);
                if let Some(File::Data { pos, .. }) = self.files.get_mut(file as usize) {
                    *pos = at;
                }
                made
            }
            _ => Ok(None),
        }
    }

    pub fn comment(&mut self, b: &[u8], line: &[u8], pos: &mut usize) -> Step {
        let end: &[u8] = if line.starts_with(b"%%BeginFont") {
            b"%%EndFont"
        } else if line.starts_with(b"%%BeginResource: font")
            || line.starts_with(b"%%BeginResource: CIDFont")
        {
            b"%%EndResource"
        } else {
            b""
        };
        if !end.is_empty() {
            let rest = b.get(*pos..).unwrap_or_default();
            let at = find(rest, end);
            self.step(at.unwrap_or(rest.len()) as u64 / 16)?;
            *pos += at.map_or(0, |at| at + end.len());
        } else if line.starts_with(b"%%BeginDocument") {
            self.nested += 1;
        } else if line.starts_with(b"%%EndDocument") {
            self.nested = self.nested.saturating_sub(1);
        } else if self.nested > 0 {
        } else if line.starts_with(b"%%Trailer") {
            self.trailer = true;
        } else if line.starts_with(b"%%EOF") {
            self.ended = true;
            *pos = b.len();
        } else if line.starts_with(b"%AI5_BeginLayer") {
            let head = b.get(*pos..).unwrap_or_default();
            let head = head.get(..head.len().min(1024)).unwrap_or_default();
            self.step(64)?;
            self.take(1024)?;
            self.art.open_layer(super::header::layer_name(head));
        } else if line.starts_with(b"%AI5_EndLayer") {
            self.art.close_layer();
        }
        Ok(())
    }

    pub fn enter(&mut self, dict: u32) -> Step {
        if self.dicts.len() >= DICTS {
            return Err(Halt::Err("dictstackoverflow"));
        }
        self.dicts.push(dict);
        Ok(())
    }
}
