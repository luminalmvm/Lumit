use super::super::files::{File, Filter};
use super::super::object::{Kind, Obj, Span};
use super::super::vm::{Halt, Op, Step, Vm};

pub(super) const OPS: &[(&str, Op)] = &[
    ("exec", |vm| {
        let obj = vm.pop()?;
        vm.exec(obj)
    }),
    ("if", |vm| {
        let run = vm.pop()?;
        if vm.pop_bool()? {
            vm.exec(run)?;
        }
        Ok(())
    }),
    ("ifelse", |vm| {
        let (no, yes) = (vm.pop()?, vm.pop()?);
        let run = if vm.pop_bool()? { yes } else { no };
        vm.exec(run)
    }),
    ("for", |vm| {
        let run = vm.pop()?;
        let (to, by, from) = (vm.pop()?, vm.pop()?, vm.pop()?);
        let ints = matches!((from.kind, by.kind), (Kind::Int(_), Kind::Int(_)));
        let all = (from.number(), by.number(), to.number());
        let (Some(from), Some(by), Some(to)) = all else {
            return Err(Halt::Err("typecheck"));
        };
        let mut n = 0u32;
        looped(vm, |vm| {
            let at = from + by * f64::from(n);
            if (by >= 0.0 && at > to) || (by < 0.0 && at < to) {
                return Err(Halt::Exit);
            }
            n = n.saturating_add(1);
            if ints {
                vm.push_int(at as i64)?;
            } else {
                vm.push_real(at)?;
            }
            vm.exec(run)
        })
    }),
    ("repeat", |vm| {
        let run = vm.pop()?;
        let mut left = vm.pop_int()?;
        if left < 0 {
            return Err(Halt::Err("rangecheck"));
        }
        looped(vm, |vm| {
            if left == 0 {
                return Err(Halt::Exit);
            }
            left -= 1;
            vm.exec(run)
        })
    }),
    ("loop", |vm| {
        let run = vm.pop()?;
        looped(vm, |vm| vm.exec(run))
    }),
    ("forall", |vm| {
        let run = vm.pop()?;
        match vm.pop()?.kind {
            Kind::Array(s) => {
                let items = vm.arena.items(s).to_vec();
                vm.step(items.len() as u64 / 8)?;
                each(vm, run, items.into_iter().map(|o| [Some(o), None]))
            }
            Kind::Str(s) => {
                let bytes = vm.arena.bytes(s).to_vec();
                vm.step(bytes.len() as u64 / 16)?;
                let of = |b: u8| [Some(Obj::of(Kind::Int(i64::from(b)))), None];
                each(vm, run, bytes.into_iter().map(of))
            }
            Kind::Dict(d) => {
                let held: Vec<_> = vm.arena.entries(d).into_iter().flatten().collect();
                let held: Vec<[Option<Obj>; 2]> = held
                    .into_iter()
                    .map(|(k, v)| [Some(super::super::object::Arena::unkey(*k)), Some(*v)])
                    .collect();
                vm.step(held.len() as u64 / 4)?;
                each(vm, run, held.into_iter())
            }
            _ => Err(Halt::Err("typecheck")),
        }
    }),
    ("exit", |_| Err(Halt::Exit)),
    ("stop", |_| Err(Halt::Stop)),
    ("quit", |_| Err(Halt::Quit)),
    ("stopped", |vm| {
        let run = vm.pop()?;
        let (running, guarded) = (vm.running.len(), vm.guarded);
        vm.guarded += 1;
        vm.put_back = false;
        vm.culprit = None;
        let done = vm.exec(run);
        vm.guarded = guarded;
        vm.put_back = false;
        vm.culprit = None;
        match done {
            Ok(()) => vm.push_kind(Kind::Bool(false)),
            Err(Halt::Stop) => {
                vm.running.truncate(running);
                vm.push_kind(Kind::Bool(true))
            }
            Err(Halt::Err(name)) => {
                vm.running.truncate(running);
                let name = Kind::Name(vm.new_name(name.as_bytes())?);
                let errors = vm.errors;
                vm.put_named(errors, "errorname", name)?;
                vm.put_named(errors, "newerror", Kind::Bool(true))?;
                vm.push_kind(Kind::Bool(true))
            }
            Err(halt) => Err(halt),
        }
    }),
    ("countexecstack", |vm| vm.push_int(vm.running.len() as i64)),
    ("execstack", |vm| {
        let s = vm.pop_array()?;
        vm.push_kind(Kind::Array(Span { len: 0, ..s }))
    }),
    ("currentfile", |vm| {
        let file = vm.running.last().copied().unwrap_or(0);
        vm.push(Obj::run(Kind::File(file)))
    }),
    ("file", |vm| {
        vm.pop_string()?;
        let name = vm.pop_string()?;
        match vm.arena.bytes(name) {
            b"%stdout" | b"%stderr" | b"%stdin" => vm.push_kind(Kind::File(1)),
            _ => Err(Halt::Err("undefinedfilename")),
        }
    }),
    ("run", no_files),
    ("deletefile", no_files),
    ("renamefile", no_files),
    ("filenameforall", no_files),
    ("filter", filter),
    ("closefile", |vm| {
        let file = vm.pop_file()?;
        if let Some(slot) = vm.files.get_mut(file as usize) {
            match slot {
                File::Main { pos } => *pos = usize::MAX,
                slot => *slot = File::Null,
            }
        }
        Ok(())
    }),
    ("status", |vm| match vm.pop()?.kind {
        Kind::File(f) => {
            let open = !matches!(vm.files.get(f as usize), Some(File::Null) | None);
            vm.push_kind(Kind::Bool(open))
        }
        _ => vm.push_kind(Kind::Bool(false)),
    }),
    ("read", |vm| {
        let file = vm.pop_file()?;
        match vm.read(file, 1)?.first() {
            Some(b) => {
                vm.push_int(i64::from(*b))?;
                vm.push_kind(Kind::Bool(true))
            }
            None => vm.push_kind(Kind::Bool(false)),
        }
    }),
    ("readstring", |vm| {
        let into = vm.pop_string()?;
        let file = vm.pop_file()?;
        let bytes = vm.read(file, into.len as usize)?;
        filled(vm, into, &bytes)
    }),
    ("readhexstring", |vm| {
        let into = vm.pop_string()?;
        let file = vm.pop_file()?;
        let bytes = vm.read_hex(file, into.len as usize)?;
        filled(vm, into, &bytes)
    }),
    ("readline", |vm| {
        let into = vm.pop_string()?;
        let file = vm.pop_file()?;
        let line = vm.read_line(file)?;
        let more = line.is_some();
        let line = line.unwrap_or_default();
        if line.len() > into.len as usize {
            return Err(Halt::Err("rangecheck"));
        }
        filled(vm, into, &line)?;
        vm.pop()?;
        vm.push_kind(Kind::Bool(more))
    }),
    ("bytesavailable", |vm| {
        vm.pop_file()?;
        vm.push_int(-1)
    }),
    ("flushfile", |vm| {
        let file = vm.pop_file()?;
        vm.skip(file, usize::MAX).map(|_| ())
    }),
    ("resetfile", |vm| vm.pop_file().map(|_| ())),
    ("flush", |_| Ok(())),
    ("write", |vm| {
        vm.pop()?;
        vm.pop_file().map(|_| ())
    }),
    ("writestring", |vm| {
        vm.pop_string()?;
        vm.pop_file().map(|_| ())
    }),
    ("writehexstring", |vm| {
        vm.pop_string()?;
        vm.pop_file().map(|_| ())
    }),
    ("print", |vm| vm.pop_string().map(|_| ())),
    ("=", |vm| vm.pop().map(|_| ())),
    ("==", |vm| vm.pop().map(|_| ())),
    ("stack", |_| Ok(())),
    ("pstack", |_| Ok(())),
    ("handleerror", |_| Ok(())),
    ("prompt", |_| Ok(())),
    ("echo", |vm| vm.pop_bool().map(|_| ())),
];

fn no_files(_: &mut Vm<'_>) -> Step {
    Err(Halt::Err("invalidfileaccess"))
}

fn looped(vm: &mut Vm<'_>, mut turn: impl FnMut(&mut Vm<'_>) -> Step) -> Step {
    loop {
        vm.step(1)?;
        match turn(vm) {
            Ok(()) => {}
            Err(Halt::Exit) => return Ok(()),
            Err(halt) => return Err(halt),
        }
    }
}

fn each(vm: &mut Vm<'_>, run: Obj, items: impl Iterator<Item = [Option<Obj>; 2]>) -> Step {
    let mut items = items;
    looped(vm, |vm| {
        let item = items.next().ok_or(Halt::Exit)?;
        for obj in item.into_iter().flatten() {
            vm.push(obj)?;
        }
        vm.exec(run)
    })
}

fn filled(vm: &mut Vm<'_>, into: Span, bytes: &[u8]) -> Step {
    let len = bytes.len().min(into.len as usize);
    for (to, from) in vm.arena.bytes_mut(into).iter_mut().zip(bytes) {
        *to = *from;
    }
    let whole = len == into.len as usize;
    vm.push_kind(Kind::Str(Span {
        len: u32::try_from(len).unwrap_or(0),
        ..into
    }))?;
    vm.push_kind(Kind::Bool(whole))
}

fn filter(vm: &mut Vm<'_>) -> Step {
    let name = match vm.pop()?.kind {
        Kind::Name(n) => vm.arena.text(n).to_vec(),
        _ => return Err(Halt::Err("typecheck")),
    };
    vm.step(name.len() as u64 / 16)?;
    if name.ends_with(b"Encode") {
        return Err(Halt::Err("undefined"));
    }
    let mut from = vm.pop()?;
    let made = if name == b"SubFileDecode" {
        let mark = match from.kind {
            Kind::Dict(d) => {
                let mark = vm.get(d, "EODString").map(|o| o.kind);
                let count = vm.get(d, "EODCount").and_then(Obj::number);
                from = vm.pop()?;
                (mark, count.unwrap_or(0.0))
            }
            mark @ Kind::Str(_) => {
                let count = vm.pop_number()?;
                from = vm.pop()?;
                (Some(mark), count)
            }
            _ => return Err(Halt::Err("typecheck")),
        };
        let bytes = match mark.0 {
            Some(Kind::Str(s)) if s.len > 256 => return Err(Halt::Err("limitcheck")),
            Some(Kind::Str(s)) => vm.arena.bytes(s).to_vec(),
            _ => Vec::new(),
        };
        Filter::UpTo {
            count: mark.1.max(0.0) as usize,
            mark: bytes,
        }
    } else {
        if let Kind::Dict(_) = from.kind {
            from = vm.pop()?;
        }
        match name.as_slice() {
            b"ASCII85Decode" => Filter::Ascii85,
            b"ASCIIHexDecode" => Filter::AsciiHex,
            b"RunLengthDecode" => Filter::RunLength,
            b"LZWDecode"
            | b"FlateDecode"
            | b"DCTDecode"
            | b"CCITTFaxDecode"
            | b"ReusableStreamDecode" => Filter::Unread,
            _ => return Err(Halt::Err("undefined")),
        }
    };
    let source = match from.kind {
        Kind::File(f) => f,
        Kind::Str(s) => {
            let bytes = vm.arena.bytes(s).to_vec();
            vm.take(bytes.len())?;
            vm.open(File::data(bytes))?
        }
        Kind::Array(_) => {
            vm.tell_left_out("Compressed data");
            1
        }
        _ => return Err(Halt::Err("typecheck")),
    };
    let file = vm.open(File::Waiting {
        from: source,
        filter: made,
    })?;
    vm.push_kind(Kind::File(file))
}
