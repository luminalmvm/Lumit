use std::rc::Rc;

use super::super::object::{Kind, Obj, Span};
use super::super::state::{
    apply, bounds, inverse, rectangle, then, turned, Matrix, Path, Seg, IDENTITY,
};
use super::super::vm::{Halt, Op, Step, Vm};
use super::numbers::degrees;

pub(super) const OPS: &[(&str, Op)] = &[
    ("matrix", |vm| {
        let made = vm.numbers(&IDENTITY)?;
        vm.push_kind(made)
    }),
    ("initmatrix", |vm| {
        vm.gs.ctm = IDENTITY;
        Ok(())
    }),
    ("identmatrix", |vm| fill_in(vm, |_| IDENTITY)),
    ("defaultmatrix", |vm| fill_in(vm, |_| IDENTITY)),
    ("currentmatrix", |vm| fill_in(vm, |vm| vm.gs.ctm)),
    ("setmatrix", |vm| {
        vm.gs.ctm = pop_matrix(vm)?;
        Ok(())
    }),
    ("translate", |vm| {
        changed(vm, |[x, y]| [1.0, 0.0, 0.0, 1.0, x, y])
    }),
    ("scale", |vm| {
        changed(vm, |[x, y]| [x, 0.0, 0.0, y, 0.0, 0.0])
    }),
    ("rotate", |vm| {
        changed(vm, |[a]| {
            let (s, c) = degrees(a);
            [c, s, -s, c, 0.0, 0.0]
        })
    }),
    ("concat", |vm| {
        let m = pop_matrix(vm)?;
        vm.gs.ctm = then(&m, &vm.gs.ctm);
        Ok(())
    }),
    ("concatmatrix", |vm| {
        let into = vm.pop_array()?;
        let (b, a) = (pop_matrix(vm)?, pop_matrix(vm)?);
        write(vm, into, then(&a, &b))
    }),
    ("invertmatrix", |vm| {
        let into = vm.pop_array()?;
        let m = back(&pop_matrix(vm)?)?;
        write(vm, into, m)
    }),
    ("transform", |vm| moved(vm, false, false)),
    ("dtransform", |vm| moved(vm, false, true)),
    ("itransform", |vm| moved(vm, true, false)),
    ("idtransform", |vm| moved(vm, true, true)),
    ("newpath", |vm| {
        clear(vm);
        Ok(())
    }),
    ("currentpoint", |vm| {
        let [x, y] = here(vm)?;
        vm.push_real(x)?;
        vm.push_real(y)
    }),
    ("moveto", |vm| {
        let p = vm.pop_numbers()?;
        move_to(vm, p)
    }),
    ("rmoveto", |vm| {
        let [p] = further(vm)?;
        move_at(vm, p)
    }),
    ("lineto", |vm| {
        let p = vm.pop_numbers()?;
        line_to(vm, p)
    }),
    ("rlineto", |vm| {
        let [p] = further(vm)?;
        extend(vm, Seg::Line(p), p)
    }),
    ("curveto", |vm| {
        let [a, b, c, d, e, f] = vm.pop_numbers()?;
        curve_to(vm, [a, b], [c, d], [e, f])
    }),
    ("rcurveto", |vm| {
        let [a, b, c] = further(vm)?;
        extend(vm, Seg::Curve(a, b, c), c)
    }),
    ("arc", |vm| arc(vm, true)),
    ("arcn", |vm| arc(vm, false)),
    ("arct", |vm| tangent(vm).map(|_| ())),
    ("arcto", |vm| {
        for n in tangent(vm)? {
            vm.push_real(n)?;
        }
        Ok(())
    }),
    ("closepath", |vm| {
        if vm.gs.at.is_some() && !matches!(vm.gs.path.last(), Some(Seg::Close) | None) {
            add(vm, Seg::Close)?;
            vm.gs.at = Some(vm.gs.from);
        }
        Ok(())
    }),
    ("flattenpath", |_| Ok(())),
    ("reversepath", reverse),
    ("strokepath", |vm| {
        if !vm.gs.path.is_empty() {
            vm.tell_left_out("Outlined stroke");
        }
        only_point(vm);
        Ok(())
    }),
    ("clippath", |vm| {
        vm.gs.path = clip_area(vm).0;
        vm.gs.at = match vm.gs.path.first() {
            Some(Seg::Move(p)) => Some(*p),
            _ => None,
        };
        vm.gs.from = vm.gs.at.unwrap_or_default();
        Ok(())
    }),
    ("pathbbox", |vm| {
        vm.step(vm.gs.path.len() as u64 / 8)?;
        let b = bounds(&vm.gs.path).ok_or(Halt::Err("nocurrentpoint"))?;
        let m = back(&vm.gs.ctm)?;
        let square: Vec<Seg> = rectangle(b)
            .into_iter()
            .map(|seg| match seg {
                Seg::Move(p) => Seg::Move(apply(&m, p)),
                Seg::Line(p) => Seg::Line(apply(&m, p)),
                other => other,
            })
            .collect();
        for n in bounds(&square).unwrap_or_default() {
            vm.push_real(n)?;
        }
        Ok(())
    }),
    ("pathforall", for_all),
    ("clip", |vm| clip(vm, false)),
    ("eoclip", |vm| clip(vm, true)),
    ("rectclip", |vm| {
        let path = rectangles(vm)?;
        clear(vm);
        narrow(vm, path, false)
    }),
    ("initclip", |vm| {
        vm.gs.clip = 0;
        Ok(())
    }),
    ("clipsave", |vm| {
        if vm.gs.clips.len() >= 64 {
            return Err(Halt::Err("limitcheck"));
        }
        let clip = vm.gs.clip;
        Rc::make_mut(&mut vm.gs.clips).push(clip);
        Ok(())
    }),
    ("cliprestore", |vm| {
        if let Some(clip) = Rc::make_mut(&mut vm.gs.clips).pop() {
            vm.gs.clip = clip;
        }
        Ok(())
    }),
    ("setbbox", |vm| vm.pop_numbers::<4>().map(|_| ())),
];

pub(super) fn matrix_of(vm: &mut Vm<'_>, obj: Obj) -> Result<Matrix, Halt> {
    let Kind::Array(s) = obj.kind else {
        return Err(Halt::Err("typecheck"));
    };
    if s.len != 6 {
        return Err(Halt::Err("rangecheck"));
    }
    let list = vm.list(s)?;
    list.try_into().map_err(|_| Halt::Err("rangecheck"))
}

pub(super) fn pop_matrix(vm: &mut Vm<'_>) -> Result<Matrix, Halt> {
    let obj = vm.pop()?;
    matrix_of(vm, obj)
}

fn back(m: &Matrix) -> Result<Matrix, Halt> {
    inverse(m).ok_or(Halt::Err("undefinedresult"))
}

fn write(vm: &mut Vm<'_>, into: Span, m: Matrix) -> Step {
    if into.len != 6 {
        return Err(Halt::Err("rangecheck"));
    }
    for (slot, n) in vm.arena.items_mut(into).iter_mut().zip(m) {
        *slot = Obj::of(Kind::Real(n));
    }
    vm.push_kind(Kind::Array(into))
}

fn fill_in(vm: &mut Vm<'_>, of: fn(&Vm<'_>) -> Matrix) -> Step {
    let into = vm.pop_array()?;
    write(vm, into, of(vm))
}

fn changed<const N: usize>(vm: &mut Vm<'_>, of: fn([f64; N]) -> Matrix) -> Step {
    if let Some(Kind::Array(into)) = vm.stack.last().map(|o| o.kind) {
        vm.pop()?;
        let m = of(vm.pop_numbers()?);
        return write(vm, into, m);
    }
    let m = of(vm.pop_numbers()?);
    vm.gs.ctm = then(&m, &vm.gs.ctm);
    Ok(())
}

fn moved(vm: &mut Vm<'_>, backwards: bool, distance: bool) -> Step {
    let mut m = vm.gs.ctm;
    if let Some(top) = vm.stack.last().copied() {
        if matches!(top.kind, Kind::Array(_)) {
            m = matrix_of(vm, top)?;
            vm.pop()?;
        }
    }
    if backwards {
        m = back(&m)?;
    }
    let p = vm.pop_numbers()?;
    let [x, y] = if distance {
        turned(&m, p)
    } else {
        apply(&m, p)
    };
    vm.push_real(x)?;
    vm.push_real(y)
}

pub(super) fn clear(vm: &mut Vm<'_>) {
    vm.gs.path = Path::default();
    vm.gs.at = None;
}

pub(super) fn only_point(vm: &mut Vm<'_>) {
    vm.gs.path = Rc::new(vm.gs.at.map(Seg::Move).into_iter().collect());
}

fn here(vm: &Vm<'_>) -> Result<[f64; 2], Halt> {
    let at = vm.gs.at.ok_or(Halt::Err("nocurrentpoint"))?;
    Ok(apply(&back(&vm.gs.ctm)?, at))
}

fn further<const N: usize>(vm: &mut Vm<'_>) -> Result<[[f64; 2]; N], Halt> {
    vm.need(N * 2)?;
    let at = vm.gs.at.ok_or(Halt::Err("nocurrentpoint"))?;
    let mut out = [[0.0; 2]; N];
    for slot in out.iter_mut().rev() {
        let p = vm.pop_numbers()?;
        let [x, y] = turned(&vm.gs.ctm, p);
        *slot = [at[0] + x, at[1] + y];
    }
    Ok(out)
}

fn add(vm: &mut Vm<'_>, seg: Seg) -> Step {
    const EACH: usize = std::mem::size_of::<Seg>();
    let sound = |p: &[f64; 2]| p.iter().all(|n| n.abs() < 1e9);
    let sound = match &seg {
        Seg::Move(p) | Seg::Line(p) => sound(p),
        Seg::Curve(a, b, p) => sound(a) && sound(b) && sound(p),
        Seg::Close => true,
    };
    if !sound {
        return Err(Halt::Err("limitcheck"));
    }
    if Rc::strong_count(&vm.gs.path) > 1 {
        let len = vm.gs.path.len();
        vm.step(len as u64 / 8)?;
        vm.take(len * EACH)?;
    }
    vm.take(EACH)?;
    Rc::make_mut(&mut vm.gs.path).push(seg);
    Ok(())
}

fn extend(vm: &mut Vm<'_>, seg: Seg, to: [f64; 2]) -> Step {
    if vm.gs.at.is_none() {
        return Err(Halt::Err("nocurrentpoint"));
    }
    if matches!(vm.gs.path.last(), Some(Seg::Close)) {
        add(vm, Seg::Move(vm.gs.from))?;
    }
    add(vm, seg)?;
    vm.gs.at = Some(to);
    Ok(())
}

fn move_at(vm: &mut Vm<'_>, p: [f64; 2]) -> Step {
    if matches!(vm.gs.path.last(), Some(Seg::Move(_))) {
        vm.step(1 + vm.gs.path.len() as u64 / 8 * u64::from(Rc::strong_count(&vm.gs.path) > 1))?;
        Rc::make_mut(&mut vm.gs.path).pop();
    }
    add(vm, Seg::Move(p))?;
    vm.gs.at = Some(p);
    vm.gs.from = p;
    Ok(())
}

fn move_to(vm: &mut Vm<'_>, p: [f64; 2]) -> Step {
    move_at(vm, apply(&vm.gs.ctm, p))
}

fn line_to(vm: &mut Vm<'_>, p: [f64; 2]) -> Step {
    let p = apply(&vm.gs.ctm, p);
    extend(vm, Seg::Line(p), p)
}

fn curve_to(vm: &mut Vm<'_>, a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> Step {
    let [a, b, c] = [a, b, c].map(|p| apply(&vm.gs.ctm, p));
    extend(vm, Seg::Curve(a, b, c), c)
}

fn sweep(vm: &mut Vm<'_>, [x, y]: [f64; 2], r: f64, from: f64, by: f64) -> Step {
    let on = |a: f64| {
        let (s, c) = degrees(a);
        ([x + r * c, y + r * s], [-r * s, r * c])
    };
    let (start, _) = on(from);
    if vm.gs.at.is_some() {
        line_to(vm, start)?;
    } else {
        move_to(vm, start)?;
    }
    let turns = (by.abs() / 360.0).floor();
    let by = if turns > 1.0 {
        by - (turns - 1.0) * 360.0 * by.signum()
    } else {
        by
    };
    let parts = (by.abs() / 90.0 - 1e-9).ceil().max(0.0) as u32;
    let each = by / f64::from(parts.max(1));
    let k = 4.0 / 3.0 * (each.to_radians() / 4.0).tan();
    for i in 0..parts {
        let (p, d) = on(from + each * f64::from(i));
        let (q, e) = on(from + each * f64::from(i + 1));
        curve_to(
            vm,
            [p[0] + d[0] * k, p[1] + d[1] * k],
            [q[0] - e[0] * k, q[1] - e[1] * k],
            q,
        )?;
    }
    Ok(())
}

fn arc(vm: &mut Vm<'_>, forwards: bool) -> Step {
    let [x, y, r, from, to] = vm.pop_numbers()?;
    let mut by = to - from;
    if forwards && by < 0.0 {
        by = by.rem_euclid(360.0);
    } else if !forwards && by > 0.0 {
        by = -((-by).rem_euclid(360.0));
    }
    sweep(vm, [x, y], r, from, by)
}

fn tangent(vm: &mut Vm<'_>) -> Result<[f64; 4], Halt> {
    let [x1, y1, x2, y2, r] = vm.pop_numbers()?;
    let [x0, y0] = here(vm)?;
    let unit = |x: f64, y: f64| {
        let d = x.hypot(y);
        (d > 1e-12).then(|| [x / d, y / d])
    };
    let sides = unit(x0 - x1, y0 - y1).zip(unit(x2 - x1, y2 - y1));
    let turn = sides.map(|(a, b)| (a, b, a[0] * b[1] - a[1] * b[0]));
    let Some((a, b, cross)) = turn.filter(|t| t.2.abs() > 1e-9) else {
        line_to(vm, [x1, y1])?;
        return Ok([x1, y1, x1, y1]);
    };
    let half = (a[0] * b[0] + a[1] * b[1]).clamp(-1.0, 1.0).acos() / 2.0;
    let far = r / half.tan();
    let start = [x1 + a[0] * far, y1 + a[1] * far];
    let end = [x1 + b[0] * far, y1 + b[1] * far];
    let mid = unit(a[0] + b[0], a[1] + b[1]).unwrap_or_default();
    let reach = r / half.sin();
    let at = [x1 + mid[0] * reach, y1 + mid[1] * reach];
    let angle = |p: [f64; 2]| (p[1] - at[1]).atan2(p[0] - at[0]).to_degrees();
    let turn = (angle(end) - angle(start)).rem_euclid(360.0);
    let by = if cross < 0.0 { turn } else { turn - 360.0 };
    let by = if by.abs() > 180.0 {
        by - 360.0 * by.signum()
    } else {
        by
    };
    sweep(vm, at, r, angle(start), by)?;
    Ok([start[0], start[1], end[0], end[1]])
}

fn reverse(vm: &mut Vm<'_>) -> Step {
    let path = Rc::clone(&vm.gs.path);
    vm.step(path.len() as u64 / 4)?;
    vm.take(std::mem::size_of_val(path.as_slice()))?;
    let mut out = Vec::with_capacity(path.len());
    let ends = |seg: &Seg| match *seg {
        Seg::Move(p) | Seg::Line(p) | Seg::Curve(_, _, p) => Some(p),
        Seg::Close => None,
    };
    let mut rest = path.as_slice();
    while !rest.is_empty() {
        let next = rest.iter().skip(1).position(|s| matches!(s, Seg::Move(_)));
        let (part, after) = rest.split_at(next.map_or(rest.len(), |n| n + 1));
        rest = after;
        let closed = matches!(part.last(), Some(Seg::Close));
        let open = part.get(..part.len() - usize::from(closed));
        let open = open.unwrap_or_default();
        out.extend(open.last().and_then(ends).map(Seg::Move));
        for pair in open.windows(2).rev() {
            if let [before, seg] = pair {
                let Some(to) = ends(before) else { continue };
                out.push(match *seg {
                    Seg::Curve(a, b, _) => Seg::Curve(b, a, to),
                    _ => Seg::Line(to),
                });
            }
        }
        if closed {
            out.push(Seg::Close);
        }
    }
    vm.gs.at = out.iter().rev().find_map(ends);
    let from = out.iter().rev().find_map(|s| match s {
        Seg::Move(p) => Some(*p),
        _ => None,
    });
    vm.gs.from = from.unwrap_or_default();
    vm.gs.path = Rc::new(out);
    Ok(())
}

pub(super) fn clip_area(vm: &Vm<'_>) -> (Path, bool, usize) {
    match vm.art.clip(vm.gs.clip) {
        Some(c) => (Rc::clone(&c.path), c.even_odd, c.parent),
        None => (Rc::new(rectangle(vm.page)), false, 0),
    }
}

fn for_all(vm: &mut Vm<'_>) -> Step {
    let (close, curve, line, start) = (vm.pop()?, vm.pop()?, vm.pop()?, vm.pop()?);
    let m = back(&vm.gs.ctm)?;
    let path = Rc::clone(&vm.gs.path);
    for seg in path.iter() {
        vm.step(1)?;
        let (run, points) = match *seg {
            Seg::Move(p) => (start, vec![p]),
            Seg::Line(p) => (line, vec![p]),
            Seg::Curve(a, b, p) => (curve, vec![a, b, p]),
            Seg::Close => (close, Vec::new()),
        };
        for p in points {
            for n in apply(&m, p) {
                vm.push_real(n)?;
            }
        }
        match vm.exec(run) {
            Err(Halt::Exit) => break,
            done => done?,
        }
    }
    Ok(())
}

fn clip(vm: &mut Vm<'_>, even_odd: bool) -> Step {
    let path = Rc::clone(&vm.gs.path);
    narrow(vm, path, even_odd)
}

pub(super) fn narrow(vm: &mut Vm<'_>, path: Path, even_odd: bool) -> Step {
    vm.step(path.len() as u64 / 8)?;
    vm.take(path.len() * 32 + 96)?;
    vm.gs.clip = vm.art.add_clip(vm.gs.clip, path, even_odd);
    Ok(())
}

pub(super) fn rectangles(vm: &mut Vm<'_>) -> Result<Path, Halt> {
    let sides = match vm.stack.last().map(|o| o.kind) {
        Some(Kind::Array(s)) => {
            vm.pop()?;
            vm.step(u64::from(s.len) / 4)?;
            vm.take(s.len as usize * 80)?;
            vm.list(s)?
        }
        _ => vm.pop_numbers::<4>()?.to_vec(),
    };
    let mut path = Vec::with_capacity(sides.len() / 4 * 5);
    for side in sides.chunks_exact(4) {
        let [x, y, w, h] = [side[0], side[1], side[2], side[3]];
        for seg in rectangle([x, y, x + w, y + h]) {
            path.push(match seg {
                Seg::Move(p) => Seg::Move(apply(&vm.gs.ctm, p)),
                Seg::Line(p) => Seg::Line(apply(&vm.gs.ctm, p)),
                other => other,
            });
        }
    }
    let far = bounds(&path).is_some_and(|b| b.iter().any(|n| n.is_nan() || n.abs() >= 1e9));
    if far {
        return Err(Halt::Err("limitcheck"));
    }
    Ok(Rc::new(path))
}
