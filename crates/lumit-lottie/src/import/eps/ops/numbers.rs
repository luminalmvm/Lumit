use super::super::object::{Kind, Obj};
use super::super::vm::{Halt, Op, Step, Vm};

pub(super) const OPS: &[(&str, Op)] = &[
    ("pop", |vm| vm.pop().map(|_| ())),
    ("exch", |vm| {
        vm.need(2)?;
        let n = vm.stack.len();
        vm.stack.swap(n - 1, n - 2);
        Ok(())
    }),
    ("dup", |vm| {
        vm.need(1)?;
        let top = vm.stack.last().copied().unwrap_or(Obj::NULL);
        vm.push(top)
    }),
    ("index", |vm| {
        let n = vm.pop_size()?;
        let from = vm.stack.len().checked_sub(n.saturating_add(1));
        let obj = from.and_then(|i| vm.stack.get(i).copied());
        vm.push(obj.ok_or(Halt::Err("stackunderflow"))?)
    }),
    ("roll", |vm| {
        let by = vm.pop_int()?;
        let n = vm.pop_size()?;
        vm.need(n)?;
        vm.step(n as u64 / 16)?;
        if n > 0 {
            let from = vm.stack.len() - n;
            let by = usize::try_from(by.rem_euclid(n as i64)).unwrap_or(0);
            if let Some(part) = vm.stack.get_mut(from..) {
                part.rotate_right(by);
            }
        }
        Ok(())
    }),
    ("clear", |vm| {
        vm.stack.clear();
        Ok(())
    }),
    ("count", |vm| vm.push_int(vm.stack.len() as i64)),
    ("mark", mark),
    ("[", mark),
    ("<<", mark),
    ("cleartomark", |vm| {
        let n = to_mark(vm)?;
        vm.stack.truncate(vm.stack.len() - n - 1);
        Ok(())
    }),
    ("counttomark", |vm| {
        let n = to_mark(vm)?;
        vm.push_int(n as i64)
    }),
    ("add", |vm| whole(vm, i64::checked_add, |a, b| a + b)),
    ("sub", |vm| whole(vm, i64::checked_sub, |a, b| a - b)),
    ("mul", |vm| whole(vm, i64::checked_mul, |a, b| a * b)),
    ("div", |vm| {
        let [a, b] = vm.pop_numbers()?;
        vm.push_real(a / b)
    }),
    ("idiv", |vm| {
        let (b, a) = (vm.pop_int()?, vm.pop_int()?);
        vm.push_int(a.checked_div(b).ok_or(Halt::Err("undefinedresult"))?)
    }),
    ("mod", |vm| {
        let (b, a) = (vm.pop_int()?, vm.pop_int()?);
        vm.push_int(a.checked_rem(b).ok_or(Halt::Err("undefinedresult"))?)
    }),
    ("abs", |vm| one(vm, i64::abs, f64::abs)),
    ("neg", |vm| one(vm, |n| -n, |n| -n)),
    ("ceiling", |vm| one(vm, |n| n, f64::ceil)),
    ("floor", |vm| one(vm, |n| n, f64::floor)),
    ("round", |vm| one(vm, |n| n, |n| (n + 0.5).floor())),
    ("truncate", |vm| one(vm, |n| n, f64::trunc)),
    ("sqrt", |vm| real(vm, f64::sqrt)),
    ("sin", |vm| real(vm, |a| degrees(a).0)),
    ("cos", |vm| real(vm, |a| degrees(a).1)),
    ("ln", |vm| real(vm, f64::ln)),
    ("log", |vm| real(vm, f64::log10)),
    ("exp", |vm| {
        let [a, b] = vm.pop_numbers()?;
        vm.push_real(a.powf(b))
    }),
    ("atan", |vm| {
        let [a, b] = vm.pop_numbers()?;
        if a == 0.0 && b == 0.0 {
            return Err(Halt::Err("undefinedresult"));
        }
        vm.push_real(a.atan2(b).to_degrees().rem_euclid(360.0))
    }),
    ("rand", |vm| {
        let next = u64::from(vm.random) * 16807 % 2_147_483_647;
        vm.random = next as u32;
        vm.push_int(next as i64)
    }),
    ("srand", |vm| {
        let n = vm.pop_int()?;
        vm.random = n.rem_euclid(2_147_483_646) as u32 + 1;
        Ok(())
    }),
    ("rrand", |vm| vm.push_int(i64::from(vm.random))),
    ("eq", |vm| {
        let same = equal(vm)?;
        vm.push_kind(Kind::Bool(same))
    }),
    ("ne", |vm| {
        let same = equal(vm)?;
        vm.push_kind(Kind::Bool(!same))
    }),
    ("gt", |vm| ordered(vm, std::cmp::Ordering::is_gt)),
    ("ge", |vm| ordered(vm, std::cmp::Ordering::is_ge)),
    ("lt", |vm| ordered(vm, std::cmp::Ordering::is_lt)),
    ("le", |vm| ordered(vm, std::cmp::Ordering::is_le)),
    ("and", |vm| bits(vm, |a, b| a & b)),
    ("or", |vm| bits(vm, |a, b| a | b)),
    ("xor", |vm| bits(vm, |a, b| a ^ b)),
    ("not", |vm| match vm.pop()?.kind {
        Kind::Bool(b) => vm.push_kind(Kind::Bool(!b)),
        Kind::Int(n) => vm.push_int(!n),
        _ => Err(Halt::Err("typecheck")),
    }),
    ("bitshift", |vm| {
        let (by, n) = (vm.pop_int()?, vm.pop_int()?);
        let n = n as u32;
        let far = u32::try_from(by.unsigned_abs()).unwrap_or(u32::MAX);
        let moved = if by >= 0 {
            n.checked_shl(far)
        } else {
            n.checked_shr(far)
        };
        vm.push_int(i64::from(moved.unwrap_or(0) as i32))
    }),
];

fn mark(vm: &mut Vm<'_>) -> Step {
    vm.push_kind(Kind::Mark)
}

pub(super) fn to_mark(vm: &mut Vm<'_>) -> Result<usize, Halt> {
    let n = vm.stack.iter().rev().position(|o| o.kind == Kind::Mark);
    vm.step(n.unwrap_or(vm.stack.len()) as u64 / 16)?;
    n.ok_or(Halt::Err("unmatchedmark"))
}

pub(super) fn degrees(a: f64) -> (f64, f64) {
    match a.rem_euclid(360.0) {
        0.0 => (0.0, 1.0),
        90.0 => (1.0, 0.0),
        180.0 => (0.0, -1.0),
        270.0 => (-1.0, 0.0),
        a => a.to_radians().sin_cos(),
    }
}

fn whole(vm: &mut Vm<'_>, ints: fn(i64, i64) -> Option<i64>, reals: fn(f64, f64) -> f64) -> Step {
    let (b, a) = (vm.pop()?, vm.pop()?);
    if let (Kind::Int(a), Kind::Int(b)) = (a.kind, b.kind) {
        if let Some(n) = ints(a, b) {
            return vm.push_int(n);
        }
    }
    match (a.number(), b.number()) {
        (Some(a), Some(b)) => vm.push_real(reals(a, b)),
        _ => Err(Halt::Err("typecheck")),
    }
}

fn one(vm: &mut Vm<'_>, ints: fn(i64) -> i64, reals: fn(f64) -> f64) -> Step {
    match vm.pop()?.kind {
        Kind::Int(n) => vm.push_int(ints(n)),
        Kind::Real(n) => vm.push_real(reals(n)),
        _ => Err(Halt::Err("typecheck")),
    }
}

fn real(vm: &mut Vm<'_>, of: fn(f64) -> f64) -> Step {
    let n = vm.pop_number()?;
    vm.push_real(of(n))
}

fn bits(vm: &mut Vm<'_>, of: fn(i64, i64) -> i64) -> Step {
    let (b, a) = (vm.pop()?, vm.pop()?);
    match (a.kind, b.kind) {
        (Kind::Int(a), Kind::Int(b)) => vm.push_int(of(a, b)),
        (Kind::Bool(a), Kind::Bool(b)) => {
            let made = of(i64::from(a), i64::from(b)) != 0;
            vm.push_kind(Kind::Bool(made))
        }
        _ => Err(Halt::Err("typecheck")),
    }
}

fn compared(vm: &mut Vm<'_>, a: Kind, b: Kind) -> Step {
    let len = |k: Kind| match k {
        Kind::Str(s) => s.len as usize,
        Kind::Name(n) => vm.arena.text(n).len(),
        _ => 0,
    };
    vm.step(len(a).min(len(b)) as u64 / 16)
}

fn equal(vm: &mut Vm<'_>) -> Result<bool, Halt> {
    let (b, a) = (vm.pop()?, vm.pop()?);
    if let (Some(a), Some(b)) = (a.number(), b.number()) {
        return Ok(a == b);
    }
    compared(vm, a.kind, b.kind)?;
    let text = |k: Kind| matches!(k, Kind::Str(_) | Kind::Name(_));
    if text(a.kind) && text(b.kind) {
        let bytes = |k: Kind| match k {
            Kind::Str(s) => vm.arena.bytes(s),
            Kind::Name(n) => vm.arena.text(n),
            _ => &[],
        };
        return Ok(bytes(a.kind) == bytes(b.kind));
    }
    Ok(a.kind == b.kind)
}

fn ordered(vm: &mut Vm<'_>, want: fn(std::cmp::Ordering) -> bool) -> Step {
    let (b, a) = (vm.pop()?, vm.pop()?);
    compared(vm, a.kind, b.kind)?;
    let order = match (a.kind, b.kind) {
        (Kind::Str(a), Kind::Str(b)) => Some(vm.arena.bytes(a).cmp(vm.arena.bytes(b))),
        _ => a
            .number()
            .zip(b.number())
            .and_then(|(a, b)| a.partial_cmp(&b)),
    };
    let order = order.ok_or(Halt::Err("typecheck"))?;
    vm.push_kind(Kind::Bool(want(order)))
}
