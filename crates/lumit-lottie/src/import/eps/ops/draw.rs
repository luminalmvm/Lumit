use std::rc::Rc;

use super::super::art::Stroke;
use super::super::colour::{cmyk, hsb, Space};
use super::super::object::{Kind, Obj};
use super::super::shading::Pattern;
use super::super::state::{then, Matrix, Paint, Path, Saved, State};
use super::super::vm::{Halt, Op, Step, Vm};
use super::path::{clear, clip_area, matrix_of, narrow, pop_matrix, rectangles};

const DEEPEST: usize = 1024;
const DASHES: u32 = 64;

pub(super) const OPS: &[(&str, Op)] = &[
    ("gsave", |vm| keep(vm, None)),
    ("grestore", grestore),
    ("grestoreall", |vm| {
        let base = vm.saved.iter().rposition(|s| s.save.is_some());
        vm.saved.truncate(base.map_or(1, |n| n + 1));
        grestore(vm)
    }),
    ("save", |vm| {
        let id = vm.saved.len() as u32;
        keep(vm, Some(id))?;
        vm.push_kind(Kind::Save(id))
    }),
    ("restore", |vm| {
        let Kind::Save(id) = vm.pop()?.kind else {
            return Err(Halt::Err("typecheck"));
        };
        let at = vm.saved.iter().rposition(|s| s.save == Some(id));
        vm.saved
            .truncate(at.ok_or(Halt::Err("invalidrestore"))? + 1);
        if let Some(saved) = vm.saved.pop() {
            vm.gs = saved.state;
        }
        Ok(())
    }),
    ("gstate", |vm| {
        vm.take(std::mem::size_of::<State>())?;
        let id = vm.kept.len() as u32;
        vm.kept.push(Rc::new(vm.gs.clone()));
        vm.push_kind(Kind::State(id))
    }),
    ("currentgstate", |vm| {
        let obj = vm.pop()?;
        let Kind::State(id) = obj.kind else {
            return Err(Halt::Err("typecheck"));
        };
        if let Some(slot) = vm.kept.get_mut(id as usize) {
            *slot = Rc::new(vm.gs.clone());
        }
        vm.push(obj)
    }),
    ("setgstate", |vm| {
        let Kind::State(id) = vm.pop()?.kind else {
            return Err(Halt::Err("typecheck"));
        };
        if let Some(state) = vm.kept.get(id as usize) {
            vm.gs = (**state).clone();
        }
        Ok(())
    }),
    ("initgraphics", |vm| {
        vm.gs = State {
            font: vm.gs.font,
            ..State::new()
        };
        Ok(())
    }),
    ("fill", |vm| fill_path(vm, false)),
    ("eofill", |vm| fill_path(vm, true)),
    ("stroke", |vm| {
        let path = Rc::clone(&vm.gs.path);
        clear(vm);
        let ctm = vm.gs.ctm;
        stroke(vm, path, &ctm)
    }),
    ("rectfill", |vm| {
        let path = rectangles(vm)?;
        let clip = vm.gs.clip;
        fill(vm, path, clip, false)
    }),
    ("rectstroke", |vm| {
        let mut pen = vm.gs.ctm;
        if let Some(top) = vm.stack.last().copied() {
            if matches!(top.kind, Kind::Array(s) if s.len == 6) {
                pen = then(&matrix_of(vm, top)?, &pen);
                vm.pop()?;
            }
        }
        let path = rectangles(vm)?;
        stroke(vm, path, &pen)
    }),
    ("shfill", |vm| {
        let shading = vm.pop_dict()?;
        let ctm = vm.gs.ctm;
        let Some(gradient) = vm.deeper(|vm| vm.gradient(shading, ctm))? else {
            vm.tell_left_out("Mesh gradient");
            return Ok(());
        };
        let (path, even_odd, clip) = clip_area(vm);
        let own = std::mem::replace(&mut vm.gs.paint, Paint::Gradient(Rc::new(gradient)));
        let done = fill(vm, path, clip, even_odd);
        vm.gs.paint = own;
        done
    }),
    ("erasepage", |_| Ok(())),
    ("image", |vm| match vm.stack.last().map(|o| o.kind) {
        Some(Kind::Dict(d)) => {
            vm.pop()?;
            picture_dict(vm, d)
        }
        _ => picture(vm, 1, true),
    }),
    ("colorimage", |vm| {
        let count = vm.pop_size()?.min(4);
        let several = vm.pop_bool()?;
        if !several {
            return picture(vm, count, true);
        }
        vm.need(count)?;
        let sources = vm.stack.split_off(vm.stack.len() - count);
        let row = size(vm, 1, true)?;
        data(vm, &sources, row)
    }),
    ("imagemask", |vm| match vm.stack.last().map(|o| o.kind) {
        Some(Kind::Dict(d)) => {
            vm.pop()?;
            picture_dict(vm, d)
        }
        _ => picture(vm, 1, false),
    }),
    ("makepattern", |vm| {
        let m = pop_matrix(vm)?;
        let from = vm.pop_dict()?;
        let entries = vm.arena.entries(from).cloned().unwrap_or_default();
        let made = vm.new_dict(entries)?;
        if let Kind::Dict(dict) = made {
            let id = vm.patterns.len() as i64;
            vm.put_named(dict, "Implementation", Kind::Int(id))?;
            let matrix = then(&m, &vm.gs.ctm);
            vm.patterns.push(Pattern { dict, matrix });
        }
        vm.push_kind(made)
    }),
    ("setpattern", |vm| {
        let obj = vm.pop()?;
        vm.gs.space = Rc::new(Space::Pattern);
        vm.gs.space_obj = None;
        set_pattern(vm, obj)
    }),
    ("execform", |vm| {
        let form = vm.pop_dict()?;
        let matrix = vm.get(form, "Matrix").ok_or(Halt::Err("undefined"))?;
        let matrix = matrix_of(vm, matrix)?;
        let run = vm.get(form, "PaintProc").ok_or(Halt::Err("undefined"))?;
        let bounds = vm.get(form, "BBox").map(|o| o.kind);
        keep(vm, None)?;
        let depth = vm.saved.len();
        vm.gs.ctm = then(&matrix, &vm.gs.ctm);
        clear(vm);
        if let Some(Kind::Array(s)) = bounds {
            if let [x, y, right, top] = vm.list(s)?[..] {
                for n in [x, y, right - x, top - y] {
                    vm.push_real(n)?;
                }
                let path = rectangles(vm)?;
                narrow(vm, path, false)?;
            }
        }
        vm.push_kind(Kind::Dict(form))?;
        vm.deeper(|vm| vm.exec(run))?;
        vm.saved.truncate(depth);
        grestore(vm)
    }),
    ("setgray", |vm| {
        let c = vm.pop_numbers::<1>()?;
        plain(vm, Space::Grey, &c)
    }),
    ("setrgbcolor", |vm| {
        let c = vm.pop_numbers::<3>()?;
        plain(vm, Space::Rgb, &c)
    }),
    ("sethsbcolor", |vm| {
        let [h, s, b] = vm.pop_numbers()?;
        plain(vm, Space::Rgb, &hsb(h, s, b))
    }),
    ("setcmykcolor", |vm| {
        let c = vm.pop_numbers::<4>()?;
        plain(vm, Space::Cmyk, &c)
    }),
    ("setcolorspace", |vm| {
        let obj = vm.pop()?;
        let space = vm.space(obj, 0)?;
        vm.set_space(space, Some(obj))
    }),
    ("setcolor", |vm| {
        if matches!(*vm.gs.space, Space::Pattern) {
            let obj = vm.pop()?;
            return set_pattern(vm, obj);
        }
        let n = vm.gs.space.count();
        vm.need(n)?;
        let from = vm.stack.split_off(vm.stack.len() - n);
        let c: Option<Vec<f64>> = from.iter().map(|o| o.number()).collect();
        vm.set_colour(c.ok_or(Halt::Err("typecheck"))?)
    }),
    ("currentcolorspace", |vm| {
        let name: &[u8] = match (&*vm.gs.space, vm.gs.space_obj) {
            (_, Some(obj)) if matches!(obj.kind, Kind::Array(_)) => return vm.push(obj),
            (Space::Rgb, _) => b"DeviceRGB",
            (Space::Cmyk, _) => b"DeviceCMYK",
            (Space::Pattern, _) => b"Pattern",
            _ => b"DeviceGray",
        };
        let name = Obj::of(Kind::Name(vm.new_name(name)?));
        let made = vm.new_array(vec![name])?;
        vm.push_kind(made)
    }),
    ("currentcolor", |vm| {
        if let Some(pattern) = vm.gs.pattern {
            return vm.push(pattern);
        }
        let colour = vm.gs.colour.clone();
        for n in colour.iter() {
            vm.push_real(*n)?;
        }
        Ok(())
    }),
    ("currentgray", |vm| {
        let [r, g, b] = rgb(vm);
        vm.push_real(0.3 * r + 0.59 * g + 0.11 * b)
    }),
    ("currentrgbcolor", |vm| {
        for n in rgb(vm) {
            vm.push_real(n)?;
        }
        Ok(())
    }),
    ("currenthsbcolor", |vm| {
        let c = rgb(vm);
        let high = c.iter().copied().fold(0.0, f64::max);
        let low = c.iter().copied().fold(1.0, f64::min);
        let d = high - low;
        let h = if d <= 0.0 {
            0.0
        } else if high == c[0] {
            (c[1] - c[2]) / d
        } else if high == c[1] {
            (c[2] - c[0]) / d + 2.0
        } else {
            (c[0] - c[1]) / d + 4.0
        };
        vm.push_real(h.rem_euclid(6.0) / 6.0)?;
        vm.push_real(if high > 0.0 { d / high } else { 0.0 })?;
        vm.push_real(high)
    }),
    ("currentcmykcolor", |vm| {
        let c = match &*vm.gs.space {
            Space::Cmyk => vm.gs.colour.to_vec(),
            _ => {
                let c = rgb(vm).map(|v| 1.0 - v);
                let k = c.iter().copied().fold(1.0, f64::min);
                vec![c[0] - k, c[1] - k, c[2] - k, k]
            }
        };
        for n in c {
            vm.push_real(n)?;
        }
        Ok(())
    }),
    ("setlinewidth", |vm| {
        vm.gs.width = vm.pop_number()?.abs();
        Ok(())
    }),
    ("currentlinewidth", |vm| vm.push_real(vm.gs.width)),
    ("setlinecap", |vm| {
        vm.gs.cap = vm.pop_int()?;
        Ok(())
    }),
    ("currentlinecap", |vm| vm.push_int(vm.gs.cap)),
    ("setlinejoin", |vm| {
        vm.gs.join = vm.pop_int()?;
        Ok(())
    }),
    ("currentlinejoin", |vm| vm.push_int(vm.gs.join)),
    ("setmiterlimit", |vm| {
        vm.gs.mitre = vm.pop_number()?.max(1.0);
        Ok(())
    }),
    ("currentmiterlimit", |vm| vm.push_real(vm.gs.mitre)),
    ("setdash", |vm| {
        let offset = vm.pop_number()?;
        let s = vm.pop_array()?;
        if s.len > DASHES {
            return Err(Halt::Err("limitcheck"));
        }
        let dashes = vm.list(s)?;
        if dashes.iter().any(|d| d.is_nan() || *d < 0.0) {
            return Err(Halt::Err("rangecheck"));
        }
        vm.gs.dash = Rc::new((dashes, offset));
        Ok(())
    }),
    ("currentdash", |vm| {
        let dash = Rc::clone(&vm.gs.dash);
        let made = vm.numbers(&dash.0)?;
        vm.push_kind(made)?;
        vm.push_real(dash.1)
    }),
    ("setflat", |vm| {
        vm.gs.flat = vm.pop_number()?;
        Ok(())
    }),
    ("currentflat", |vm| vm.push_real(vm.gs.flat)),
    ("setstrokeadjust", |vm| {
        vm.gs.adjust = vm.pop_bool()?;
        Ok(())
    }),
    ("currentstrokeadjust", |vm| {
        vm.push_kind(Kind::Bool(vm.gs.adjust))
    }),
    ("setoverprint", |vm| {
        vm.gs.overprint = vm.pop_bool()?;
        Ok(())
    }),
    ("currentoverprint", |vm| {
        vm.push_kind(Kind::Bool(vm.gs.overprint))
    }),
];

fn keep(vm: &mut Vm<'_>, save: Option<u32>) -> Step {
    if vm.saved.len() >= DEEPEST {
        return Err(Halt::Err("limitcheck"));
    }
    vm.saved.push(Saved {
        state: vm.gs.clone(),
        save,
    });
    Ok(())
}

fn grestore(vm: &mut Vm<'_>) -> Step {
    match vm.saved.last() {
        Some(saved) if saved.save.is_some() => vm.gs = saved.state.clone(),
        Some(_) => {
            if let Some(saved) = vm.saved.pop() {
                vm.gs = saved.state;
            }
        }
        None => {}
    }
    Ok(())
}

fn rgb(vm: &Vm<'_>) -> [f64; 3] {
    match (&vm.gs.paint, &*vm.gs.space) {
        (_, Space::Cmyk) => {
            let c = |i: usize| vm.gs.colour.get(i).copied().unwrap_or(0.0);
            cmyk([c(0), c(1), c(2), c(3)])
        }
        (Paint::Flat(c), _) => c.map(|v| v.clamp(0.0, 1.0)),
        _ => [0.0; 3],
    }
}

fn plain(vm: &mut Vm<'_>, space: Space, c: &[f64]) -> Step {
    vm.gs.space = Rc::new(space);
    vm.gs.space_obj = None;
    vm.gs.pattern = None;
    vm.set_colour(c.to_vec())
}

fn set_pattern(vm: &mut Vm<'_>, obj: Obj) -> Step {
    let dict = match obj.kind {
        Kind::Dict(d) => d,
        Kind::Null => {
            vm.gs.paint = Paint::Nothing;
            return Ok(());
        }
        _ => return Err(Halt::Err("typecheck")),
    };
    let number = |vm: &mut Vm<'_>, name: &str| vm.get(dict, name).and_then(Obj::number);
    let id = number(vm, "Implementation").ok_or(Halt::Err("typecheck"))?;
    let pattern = vm.patterns.get(id as usize).copied();
    let pattern = pattern.ok_or(Halt::Err("rangecheck"))?;
    if number(vm, "PaintType") == Some(2.0) {
        while vm.stack.last().is_some_and(|o| o.number().is_some()) {
            vm.pop()?;
        }
    }
    vm.gs.pattern = Some(obj);
    vm.gs.paint = vm.deeper(|vm| vm.pattern_paint(pattern))?;
    Ok(())
}

fn drawn(vm: &mut Vm<'_>, path: &Path, clip: usize) -> Result<bool, Halt> {
    if path.len() < 2 {
        return Ok(false);
    }
    if vm.paged {
        vm.tell_left_out("Pages after the first");
        return Ok(false);
    }
    match vm.gs.paint {
        Paint::Nothing => return Ok(false),
        Paint::Unknown => {
            let dict = match vm.gs.pattern.map(|o| o.kind) {
                Some(Kind::Dict(d)) => Some(d),
                _ => None,
            };
            let kind = dict.and_then(|d| vm.get(d, "PatternType"));
            let mesh = kind.and_then(Obj::number) == Some(2.0);
            vm.tell_left_out(if mesh { "Mesh gradient" } else { "Pattern" });
            return Ok(false);
        }
        _ => {}
    }
    vm.take_item()?;
    let chain = vm.art.chain_len(clip);
    vm.step(chain + path.len() as u64 / 4)?;
    vm.take(path.len() * 32 + chain as usize * 40 + 128)?;
    Ok(true)
}

fn fill_path(vm: &mut Vm<'_>, even_odd: bool) -> Step {
    let path = Rc::clone(&vm.gs.path);
    clear(vm);
    let clip = vm.gs.clip;
    fill(vm, path, clip, even_odd)
}

fn fill(vm: &mut Vm<'_>, path: Path, clip: usize, even_odd: bool) -> Step {
    if drawn(vm, &path, clip)? {
        let paint = vm.gs.paint.clone();
        vm.art.fill(path, clip, paint, even_odd);
        clipped(vm);
    }
    Ok(())
}

fn clipped(vm: &mut Vm<'_>) {
    if std::mem::take(&mut vm.art.cut) {
        vm.tell_approximated("Clip path");
    }
}

fn stroke(vm: &mut Vm<'_>, path: Path, pen: &Matrix) -> Step {
    let clip = vm.gs.clip;
    if !drawn(vm, &path, clip)? {
        return Ok(());
    }
    let [a, b, c, d, ..] = *pen;
    let det = (a * d - b * c).abs();
    let sum = a * a + b * b + c * c + d * d;
    let spread = (sum * sum - 4.0 * det * det).max(0.0).sqrt();
    let wide = ((sum + spread) / 2.0).sqrt();
    let thin = ((sum - spread) / 2.0).max(0.0).sqrt();
    if vm.gs.width > 0.0 && wide > thin * 1.01 {
        vm.tell_approximated("Stroke width");
    }
    let scale = det.sqrt();
    let width = vm.gs.width * scale;
    let dash = Rc::clone(&vm.gs.dash);
    let dashed = dash.0.iter().sum::<f64>() * scale > 1e-3;
    let stroke = Stroke {
        paint: vm.gs.paint.clone(),
        width: if width > 0.0 { width } else { 1.0 },
        cap: vm.gs.cap,
        join: vm.gs.join,
        mitre: vm.gs.mitre,
        dashes: match dashed {
            true => dash.0.iter().map(|d| d * scale).collect(),
            false => Vec::new(),
        },
        offset: dash.1 * scale,
    };
    vm.art.stroke(path, clip, stroke);
    clipped(vm);
    Ok(())
}

fn size(vm: &mut Vm<'_>, count: usize, deep: bool) -> Result<usize, Halt> {
    pop_matrix(vm)?;
    let bits = if deep {
        vm.pop_size()?
    } else {
        vm.pop()?;
        1
    };
    let (high, wide) = (vm.pop_size()?, vm.pop_size()?);
    Ok(bytes(wide, high, bits.saturating_mul(count)))
}

fn bytes(wide: usize, high: usize, bits: usize) -> usize {
    wide.saturating_mul(bits).div_ceil(8).saturating_mul(high)
}

fn picture(vm: &mut Vm<'_>, count: usize, deep: bool) -> Step {
    let source = vm.pop()?;
    let need = size(vm, count, deep)?;
    data(vm, &[source], need)
}

fn picture_dict(vm: &mut Vm<'_>, dict: u32) -> Step {
    let mut dicts = vec![dict];
    for part in ["DataDict", "MaskDict"] {
        if let Some(Kind::Dict(d)) = vm.get(dict, part).map(|o| o.kind) {
            dicts.push(d);
        }
    }
    for d in dicts {
        let Some(source) = vm.get(d, "DataSource") else {
            continue;
        };
        let number = |vm: &mut Vm<'_>, name: &str| {
            let n = vm.get(d, name).and_then(Obj::number);
            n.unwrap_or(1.0).max(0.0) as usize
        };
        let (wide, high) = (number(vm, "Width"), number(vm, "Height"));
        let bits = number(vm, "BitsPerComponent");
        let several = vm.get(d, "MultipleDataSources").map(|o| o.kind);
        match (several, source.kind) {
            (Some(Kind::Bool(true)), Kind::Array(s)) => {
                vm.step(u64::from(s.len) / 8)?;
                let held = s.len as usize * std::mem::size_of::<Obj>();
                vm.holding(held, |vm| {
                    let sources = vm.arena.items(s).to_vec();
                    data(vm, &sources, bytes(wide, high, bits))
                })?;
            }
            _ => {
                let bits = bits.saturating_mul(vm.gs.space.count().max(1));
                data(vm, &[source], bytes(wide, high, bits))?;
            }
        }
    }
    Ok(())
}

fn data(vm: &mut Vm<'_>, sources: &[Obj], need: usize) -> Step {
    vm.tell_left_out("Picture");
    let mut got = 0usize;
    while got < need {
        let mut read = 0;
        for source in sources {
            vm.step(1)?;
            read = match source.kind {
                Kind::File(f) => vm.skip(f, need)?,
                Kind::Array(_) => {
                    vm.exec(Obj::run(source.kind))?;
                    vm.pop_string()?.len as usize
                }
                _ => need,
            };
        }
        if read == 0 {
            break;
        }
        got = got.saturating_add(read);
    }
    Ok(())
}
