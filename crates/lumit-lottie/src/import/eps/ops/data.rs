use super::super::header::name_of;
use super::super::lexer::number;
use super::super::object::{Entries, Kind, Obj, Span};
use super::super::vm::{Halt, Op, Step, Vm};
use super::numbers::to_mark;

pub(super) const OPS: &[(&str, Op)] = &[
    ("copy", copy),
    ("array", |vm| {
        let n = vm.pop_size()?;
        blank(vm, n)
    }),
    ("]", |vm| {
        let n = to_mark(vm)?;
        let items = vm.stack.split_off(vm.stack.len() - n);
        vm.pop()?;
        let made = vm.new_array(items)?;
        vm.push_kind(made)
    }),
    ("packedarray", |vm| {
        let n = vm.pop_size()?;
        vm.need(n)?;
        let items = vm.stack.split_off(vm.stack.len() - n);
        let made = vm.new_array(items)?;
        vm.push_kind(made)
    }),
    ("setpacking", |vm| vm.pop_bool().map(|_| ())),
    ("currentpacking", |vm| vm.push_kind(Kind::Bool(false))),
    (">>", |vm| {
        let n = to_mark(vm)?;
        let items = vm.stack.split_off(vm.stack.len() - n);
        vm.pop()?;
        let made = vm.new_dict(Entries::new())?;
        if let Kind::Dict(d) = made {
            for pair in items.chunks(2) {
                match pair {
                    [key, value] => vm.put(d, *key, *value)?,
                    _ => return Err(Halt::Err("rangecheck")),
                }
            }
        }
        vm.push_kind(made)
    }),
    ("length", |vm| {
        let n = match vm.pop()?.kind {
            Kind::Array(s) | Kind::Str(s) => s.len as usize,
            Kind::Name(n) => vm.arena.text(n).len(),
            Kind::Dict(d) => vm.arena.entries(d).map_or(0, |e| e.len()),
            _ => return Err(Halt::Err("typecheck")),
        };
        vm.push_int(n as i64)
    }),
    ("maxlength", |vm| {
        let d = vm.pop_dict()?;
        let n = vm.arena.entries(d).map_or(0, |e| e.len());
        vm.push_int(n as i64 + 128)
    }),
    ("get", |vm| {
        let key = vm.pop()?;
        let from = vm.pop()?;
        let obj = match from.kind {
            Kind::Array(s) => at(key).and_then(|i| vm.arena.items(s).get(i).copied()),
            Kind::Str(s) => at(key)
                .and_then(|i| vm.arena.bytes(s).get(i))
                .map(|b| Obj::of(Kind::Int(i64::from(*b)))),
            Kind::Dict(d) => {
                let found = held(vm, d, key)?;
                return vm.push(found.ok_or(Halt::Err("undefined"))?);
            }
            _ => return Err(Halt::Err("typecheck")),
        };
        vm.push(obj.ok_or(Halt::Err("rangecheck"))?)
    }),
    ("put", |vm| {
        let (value, key) = (vm.pop()?, vm.pop()?);
        match vm.pop()?.kind {
            Kind::Array(s) => {
                let slot = at(key).and_then(|i| vm.arena.items_mut(s).get_mut(i));
                *slot.ok_or(Halt::Err("rangecheck"))? = value;
            }
            Kind::Str(s) => {
                let byte = value.number().ok_or(Halt::Err("typecheck"))? as i64 as u8;
                let slot = at(key).and_then(|i| vm.arena.bytes_mut(s).get_mut(i));
                *slot.ok_or(Halt::Err("rangecheck"))? = byte;
            }
            Kind::Dict(d) => vm.put(d, key, value)?,
            _ => return Err(Halt::Err("typecheck")),
        }
        Ok(())
    }),
    ("getinterval", |vm| {
        let (len, from) = (vm.pop_size()?, vm.pop_size()?);
        let obj = vm.pop()?;
        let kind = match obj.kind {
            Kind::Array(s) => Kind::Array(part(s, from, len)?),
            Kind::Str(s) => Kind::Str(part(s, from, len)?),
            _ => return Err(Halt::Err("typecheck")),
        };
        vm.push(Obj { kind, ..obj })
    }),
    ("putinterval", |vm| {
        let from = vm.pop()?;
        let start = vm.pop_size()?;
        let into = vm.pop()?;
        write(vm, into, start, from)
    }),
    ("astore", |vm| {
        let s = vm.pop_array()?;
        let n = s.len as usize;
        vm.need(n)?;
        let items = vm.stack.split_off(vm.stack.len() - n);
        vm.step(n as u64 / 8)?;
        vm.arena.items_mut(s).copy_from_slice(&items);
        vm.push_kind(Kind::Array(s))
    }),
    ("aload", |vm| {
        let obj = vm.pop()?;
        let Kind::Array(s) = obj.kind else {
            return Err(Halt::Err("typecheck"));
        };
        vm.step(u64::from(s.len) / 8)?;
        for item in vm.arena.items(s).to_vec() {
            vm.push(item)?;
        }
        vm.push(obj)
    }),
    ("dict", |vm| {
        vm.pop_size()?;
        let made = vm.new_dict(Entries::new())?;
        vm.push_kind(made)
    }),
    ("begin", |vm| {
        let d = vm.pop_dict()?;
        vm.enter(d)
    }),
    ("end", |vm| {
        if vm.dicts.len() <= 3 {
            return Err(Halt::Err("dictstackunderflow"));
        }
        vm.dicts.pop();
        Ok(())
    }),
    ("def", |vm| {
        let (value, key) = (vm.pop()?, vm.pop()?);
        let d = vm.dicts.last().copied().unwrap_or(vm.user);
        vm.put(d, key, value)
    }),
    ("store", |vm| {
        let (value, key) = (vm.pop()?, vm.pop()?);
        let found = place(vm, key)?;
        let top = vm.dicts.last().copied().unwrap_or(vm.user);
        vm.put(found.map_or(top, |(d, _)| d), key, value)
    }),
    ("load", |vm| {
        let key = vm.pop()?;
        let found = place(vm, key)?;
        vm.push(found.ok_or(Halt::Err("undefined"))?.1)
    }),
    ("where", |vm| {
        let key = vm.pop()?;
        if let Some((d, _)) = place(vm, key)? {
            vm.push_kind(Kind::Dict(d))?;
            return vm.push_kind(Kind::Bool(true));
        }
        vm.push_kind(Kind::Bool(false))
    }),
    ("known", |vm| {
        let key = vm.pop()?;
        let d = vm.pop_dict()?;
        let found = held(vm, d, key)?.is_some();
        vm.push_kind(Kind::Bool(found))
    }),
    ("undef", |vm| {
        let key = vm.pop()?;
        let d = vm.pop_dict()?;
        let key = vm.key(key)?;
        if let Some(entries) = vm.arena.entries_mut(d) {
            entries.remove(&key);
        }
        Ok(())
    }),
    ("currentdict", |vm| {
        let d = vm.dicts.last().copied().unwrap_or(vm.user);
        vm.push_kind(Kind::Dict(d))
    }),
    ("countdictstack", |vm| vm.push_int(vm.dicts.len() as i64)),
    ("dictstack", |vm| {
        let s = vm.pop_array()?;
        let held: Vec<Obj> = vm.dicts.iter().map(|d| Obj::of(Kind::Dict(*d))).collect();
        let into = part(s, 0, held.len())?;
        vm.arena.items_mut(into).copy_from_slice(&held);
        vm.push_kind(Kind::Array(into))
    }),
    ("cleardictstack", |vm| {
        vm.dicts.truncate(3);
        Ok(())
    }),
    ("string", |vm| {
        let n = vm.pop_size()?;
        vm.take(n)?;
        let made = vm.new_string(vec![0; n])?;
        vm.push_kind(made)
    }),
    ("anchorsearch", |vm| search(vm, true)),
    ("search", |vm| search(vm, false)),
    ("token", token),
    ("cvs", |vm| {
        let into = vm.pop_string()?;
        let obj = vm.pop()?;
        let text = shown(vm, obj);
        vm.step(text.len() as u64 / 16)?;
        if text.len() > into.len as usize {
            return Err(Halt::Err("rangecheck"));
        }
        let into = part(into, 0, text.len())?;
        vm.arena.bytes_mut(into).copy_from_slice(&text);
        vm.push_kind(Kind::Str(into))
    }),
    ("cvrs", |vm| {
        let into = vm.pop_string()?;
        let base = vm.pop_int()?;
        let n = vm.pop_number()?;
        let text = match u32::try_from(base) {
            Ok(10) => real_text(n).into_bytes(),
            Ok(base @ 2..=36) => radix(n as i64 as u32, base),
            _ => return Err(Halt::Err("rangecheck")),
        };
        let into = part(into, 0, text.len())?;
        vm.arena.bytes_mut(into).copy_from_slice(&text);
        vm.push_kind(Kind::Str(into))
    }),
    ("cvi", |vm| {
        let n = parsed(vm)?.trunc();
        vm.push_int(n.clamp(-2_147_483_648.0, 2_147_483_647.0) as i64)
    }),
    ("cvr", |vm| {
        let n = parsed(vm)?;
        vm.push_real(n)
    }),
    ("cvn", |vm| {
        let obj = vm.pop()?;
        let Kind::Str(s) = obj.kind else {
            return Err(Halt::Err("typecheck"));
        };
        vm.step(u64::from(s.len) / 16)?;
        let text = vm.arena.bytes(s).to_vec();
        let kind = Kind::Name(vm.new_name(&text)?);
        vm.push(Obj { kind, ..obj })
    }),
    ("cvx", |vm| marked(vm, true)),
    ("cvlit", |vm| marked(vm, false)),
    ("xcheck", |vm| {
        let exec = vm.pop()?.exec;
        vm.push_kind(Kind::Bool(exec))
    }),
    ("type", |vm| {
        let name = name_of(vm.pop()?.kind);
        let name = vm.new_name(name.as_bytes())?;
        vm.push(Obj::run(Kind::Name(name)))
    }),
    ("executeonly", |vm| vm.need(1)),
    ("noaccess", |vm| vm.need(1)),
    ("readonly", |vm| vm.need(1)),
    ("rcheck", yes),
    ("wcheck", yes),
    ("gcheck", yes),
    ("bind", |vm| {
        vm.need(1)?;
        if let Some(Obj {
            kind: Kind::Array(s),
            ..
        }) = vm.stack.last().copied()
        {
            bind(vm, s)?;
        }
        Ok(())
    }),
];

fn yes(vm: &mut Vm<'_>) -> Step {
    vm.pop()?;
    vm.push_kind(Kind::Bool(true))
}

fn blank(vm: &mut Vm<'_>, n: usize) -> Step {
    vm.take(n.saturating_mul(std::mem::size_of::<Obj>()))?;
    let made = vm.new_array(vec![Obj::NULL; n])?;
    vm.push_kind(made)
}

fn at(key: Obj) -> Option<usize> {
    match key.kind {
        Kind::Int(n) => usize::try_from(n).ok(),
        _ => None,
    }
}

fn part(s: Span, from: usize, len: usize) -> Result<Span, Halt> {
    let fits = from
        .checked_add(len)
        .is_some_and(|end| end <= s.len as usize);
    if !fits {
        return Err(Halt::Err("rangecheck"));
    }
    Ok(Span {
        id: s.id,
        at: s.at + from as u32,
        len: len as u32,
    })
}

fn write(vm: &mut Vm<'_>, into: Obj, start: usize, from: Obj) -> Step {
    match (into.kind, from.kind) {
        (Kind::Array(to), Kind::Array(from)) => {
            let to = part(to, start, from.len as usize)?;
            let items = vm.arena.items(from).to_vec();
            vm.step(items.len() as u64 / 8)?;
            vm.arena.items_mut(to).copy_from_slice(&items);
            Ok(())
        }
        (Kind::Str(to), Kind::Str(from)) => {
            let to = part(to, start, from.len as usize)?;
            let bytes = vm.arena.bytes(from).to_vec();
            vm.step(bytes.len() as u64 / 16)?;
            vm.arena.bytes_mut(to).copy_from_slice(&bytes);
            Ok(())
        }
        _ => Err(Halt::Err("typecheck")),
    }
}

fn copy(vm: &mut Vm<'_>) -> Step {
    let top = vm.pop()?;
    match top.kind {
        Kind::Int(n) => {
            let n = usize::try_from(n).map_err(|_| Halt::Err("rangecheck"))?;
            vm.need(n)?;
            vm.step(n as u64 / 8)?;
            let from = vm.stack.len() - n;
            for i in from..from + n {
                let obj = vm.stack.get(i).copied().unwrap_or(Obj::NULL);
                vm.push(obj)?;
            }
            Ok(())
        }
        Kind::Dict(to) => {
            let from = vm.pop_dict()?;
            let entries = vm.arena.entries(from).cloned().unwrap_or_default();
            vm.take(entries.len() * 80)?;
            if let Some(into) = vm.arena.entries_mut(to) {
                into.extend(entries);
            }
            vm.push(top)
        }
        Kind::Array(to) | Kind::Str(to) => {
            let from = vm.pop()?;
            let len = match from.kind {
                Kind::Array(s) | Kind::Str(s) => s.len as usize,
                _ => return Err(Halt::Err("typecheck")),
            };
            write(vm, top, 0, from)?;
            let to = part(to, 0, len)?;
            let kind = match top.kind {
                Kind::Str(_) => Kind::Str(to),
                _ => Kind::Array(to),
            };
            vm.push(Obj { kind, ..top })
        }
        Kind::State(to) => {
            let from = vm.pop()?;
            if let Kind::State(from) = from.kind {
                let state = vm.kept.get(from as usize).cloned();
                if let (Some(state), Some(slot)) = (state, vm.kept.get_mut(to as usize)) {
                    *slot = state;
                }
            }
            vm.push(top)
        }
        _ => Err(Halt::Err("typecheck")),
    }
}

fn held(vm: &mut Vm<'_>, dict: u32, key: Obj) -> Result<Option<Obj>, Halt> {
    let key = vm.key(key)?;
    Ok(vm.arena.entries(dict).and_then(|e| e.get(&key)).copied())
}

fn place(vm: &mut Vm<'_>, key: Obj) -> Result<Option<(u32, Obj)>, Halt> {
    let key = vm.key(key)?;
    Ok(vm
        .dicts
        .iter()
        .rev()
        .find_map(|d| Some((*d, *vm.arena.entries(*d)?.get(&key)?))))
}

fn marked(vm: &mut Vm<'_>, exec: bool) -> Step {
    let obj = vm.pop()?;
    vm.push(Obj { exec, ..obj })
}

fn search(vm: &mut Vm<'_>, anchored: bool) -> Step {
    let (find, within) = (vm.pop_string()?, vm.pop_string()?);
    vm.step(u64::from(within.len) * u64::from(find.len) / 64)?;
    let (needle, hay) = (vm.arena.bytes(find), vm.arena.bytes(within));
    let found = if anchored {
        hay.starts_with(needle).then_some(0)
    } else {
        (0..=hay.len().saturating_sub(needle.len()))
            .find(|i| hay.get(*i..).is_some_and(|h| h.starts_with(needle)))
    };
    let Some(i) = found else {
        vm.push_kind(Kind::Str(within))?;
        return vm.push_kind(Kind::Bool(false));
    };
    let end = i + find.len as usize;
    let rest = part(within, end, within.len as usize - end)?;
    vm.push_kind(Kind::Str(rest))?;
    vm.push_kind(Kind::Str(part(within, i, find.len as usize)?))?;
    if !anchored {
        vm.push_kind(Kind::Str(part(within, 0, i)?))?;
    }
    vm.push_kind(Kind::Bool(true))
}

fn token(vm: &mut Vm<'_>) -> Step {
    match vm.pop()?.kind {
        Kind::File(f) => {
            let made = vm.next_token(f)?;
            if let Some(obj) = made {
                vm.push(obj)?;
            }
            vm.push_kind(Kind::Bool(made.is_some()))
        }
        Kind::Str(s) => {
            let bytes = vm.arena.bytes(s).to_vec();
            vm.step(bytes.len() as u64 / 16)?;
            let mut pos = 0;
            let made = vm.token(&bytes, &mut pos, false)?;
            if let Some(obj) = made {
                let rest = part(s, pos, s.len as usize - pos)?;
                vm.push_kind(Kind::Str(rest))?;
                vm.push(obj)?;
            }
            vm.push_kind(Kind::Bool(made.is_some()))
        }
        _ => Err(Halt::Err("typecheck")),
    }
}

fn parsed(vm: &mut Vm<'_>) -> Result<f64, Halt> {
    let obj = vm.pop()?;
    match obj.kind {
        Kind::Str(s) => {
            vm.step(u64::from(s.len) / 16)?;
            number(vm.arena.bytes(s).trim_ascii()).and_then(|k| Obj::of(k).number())
        }
        _ => obj.number(),
    }
    .ok_or(Halt::Err("typecheck"))
}

fn real_text(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{n:.1}")
    } else {
        format!("{}", n as f32)
    }
}

fn radix(mut n: u32, base: u32) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let digit = char::from_digit(n % base, base).unwrap_or('0');
        out.push(digit.to_ascii_uppercase() as u8);
        n /= base;
        if n == 0 {
            break;
        }
    }
    out.reverse();
    out
}

fn shown(vm: &Vm<'_>, obj: Obj) -> Vec<u8> {
    match obj.kind {
        Kind::Int(n) => n.to_string().into_bytes(),
        Kind::Real(n) => real_text(n).into_bytes(),
        Kind::Bool(b) => b.to_string().into_bytes(),
        Kind::Str(s) => vm.arena.bytes(s).to_vec(),
        Kind::Name(n) => vm.arena.text(n).to_vec(),
        _ => b"--nostringval--".to_vec(),
    }
}

fn bind(vm: &mut Vm<'_>, s: Span) -> Step {
    for i in 0..s.len as usize {
        vm.step(1)?;
        let Some(obj) = vm.arena.items(s).get(i).copied() else {
            break;
        };
        match obj.kind {
            Kind::Array(inner) if obj.exec && inner.id != s.id => {
                vm.deeper(|vm| bind(vm, inner))?;
            }
            Kind::Name(n) if obj.exec => {
                if let Some(op) = vm.lookup(n).filter(|o| matches!(o.kind, Kind::Op(_))) {
                    if let Some(slot) = vm.arena.items_mut(s).get_mut(i) {
                        *slot = op;
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}
