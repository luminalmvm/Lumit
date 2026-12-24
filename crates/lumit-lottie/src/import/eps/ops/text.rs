use super::super::object::{Entries, Kind, Obj};
use super::super::state::{then, Matrix};
use super::super::vm::{Halt, Op, Step, Vm};
use super::device::drop_many;
use super::path::{matrix_of, only_point, pop_matrix};

const UNIT: Matrix = [0.001, 0.0, 0.0, 0.001, 0.0, 0.0];

pub(super) const OPS: &[(&str, Op)] = &[
    ("findfont", |vm| {
        let name = vm.pop()?;
        find_font(vm, name)
    }),
    ("definefont", |vm| {
        let (font, name) = (vm.pop()?, vm.pop()?);
        let Kind::Dict(d) = font.kind else {
            return Err(Halt::Err("typecheck"));
        };
        vm.put_named(d, "FID", Kind::Int(i64::from(d)))?;
        vm.put(vm.fonts, name, font)?;
        vm.push(font)
    }),
    ("undefinefont", |vm| {
        let name = vm.pop()?;
        let key = vm.key(name)?;
        if let Some(fonts) = vm.arena.entries_mut(vm.fonts) {
            fonts.remove(&key);
        }
        Ok(())
    }),
    ("makefont", |vm| {
        let m = pop_matrix(vm)?;
        made(vm, m)
    }),
    ("scalefont", |vm| {
        let s = vm.pop_number()?;
        made(vm, [s, 0.0, 0.0, s, 0.0, 0.0])
    }),
    ("selectfont", |vm| {
        let size = vm.pop()?;
        let m = match size.number() {
            Some(s) => [s, 0.0, 0.0, s, 0.0, 0.0],
            None => matrix_of(vm, size)?,
        };
        let name = vm.pop()?;
        find_font(vm, name)?;
        made(vm, m)?;
        vm.gs.font = Some(vm.pop_dict()?);
        Ok(())
    }),
    ("setfont", |vm| {
        vm.gs.font = Some(vm.pop_dict()?);
        Ok(())
    }),
    ("currentfont", |vm| match vm.gs.font {
        Some(d) => vm.push_kind(Kind::Dict(d)),
        None => {
            let name = Obj::of(Kind::Name(vm.new_name(b"Courier")?));
            find_font(vm, name)
        }
    }),
    ("stringwidth", |vm| {
        vm.pop_string()?;
        vm.push_int(0)?;
        vm.push_int(0)
    }),
    ("show", |vm| shown(vm, 0)),
    ("ashow", |vm| shown(vm, 2)),
    ("widthshow", |vm| shown(vm, 3)),
    ("awidthshow", |vm| shown(vm, 5)),
    ("kshow", |vm| shown(vm, 1)),
    ("cshow", |vm| shown(vm, 1)),
    ("xshow", placed),
    ("yshow", placed),
    ("xyshow", placed),
    ("glyphshow", |vm| {
        vm.pop()?;
        vm.tell_left_out("Text");
        Ok(())
    }),
    ("charpath", |vm| {
        vm.pop_bool()?;
        shown(vm, 0)?;
        only_point(vm);
        Ok(())
    }),
    ("setcharwidth", |vm| drop_many(vm, 2)),
    ("setcachedevice", |vm| drop_many(vm, 6)),
    ("setcachedevice2", |vm| drop_many(vm, 10)),
    ("setcachelimit", |vm| drop_many(vm, 1)),
    ("eexec", |vm| {
        let file = vm.pop_file()?;
        if let Some(
            font @ Obj {
                kind: Kind::Dict(d),
                ..
            },
        ) = vm.stack.last().copied()
        {
            vm.pop()?;
            if let Some(name) = vm.get(d, "FontName") {
                vm.put(vm.fonts, name, font)?;
            }
        }
        vm.push_kind(Kind::Mark)?;
        if vm.skip_past(file, b"cleartomark")? {
            return Ok(());
        }
        Err(Halt::Err("ioerror"))
    }),
    ("StartData", |vm| {
        let len = vm.pop_size()?;
        vm.pop()?;
        let file = vm.running.last().copied().unwrap_or(0);
        vm.skip(file, len.saturating_add(1)).map(|_| ())
    }),
];

pub(super) fn find_font(vm: &mut Vm<'_>, name: Obj) -> Step {
    let key = vm.key(name)?;
    let held = vm.arena.entries(vm.fonts).and_then(|f| f.get(&key));
    if let Some(font) = held.copied() {
        return vm.push(font);
    }
    let font = vm.new_dict(Entries::new())?;
    if let Kind::Dict(d) = font {
        let matrix = vm.numbers(&UNIT)?;
        let bounds = vm.numbers(&[0.0, -200.0, 1000.0, 800.0])?;
        let encoding = vm.get(vm.system, "StandardEncoding");
        vm.put_named(d, "FontType", Kind::Int(1))?;
        vm.put_named(d, "FontName", name.kind)?;
        vm.put_named(d, "FontMatrix", matrix)?;
        vm.put_named(d, "FontBBox", bounds)?;
        vm.put_named(d, "Encoding", encoding.unwrap_or(Obj::NULL).kind)?;
        for part in ["FontInfo", "CharStrings", "Private"] {
            let made = vm.new_dict(Entries::new())?;
            vm.put_named(d, part, made)?;
        }
    }
    vm.put(vm.fonts, name, Obj::of(font))?;
    vm.push_kind(font)
}

fn made(vm: &mut Vm<'_>, m: Matrix) -> Step {
    let from = vm.pop_dict()?;
    let own = match vm.get(from, "FontMatrix") {
        Some(own) => matrix_of(vm, own)?,
        None => UNIT,
    };
    let entries = vm.arena.entries(from).cloned().unwrap_or_default();
    let font = vm.new_dict(entries)?;
    if let Kind::Dict(d) = font {
        let matrix = vm.numbers(&then(&own, &m))?;
        vm.put_named(d, "FontMatrix", matrix)?;
    }
    vm.push_kind(font)
}

fn shown(vm: &mut Vm<'_>, beside: usize) -> Step {
    let text = vm.pop_string()?;
    drop_many(vm, beside)?;
    if vm.gs.at.is_none() {
        return Err(Halt::Err("nocurrentpoint"));
    }
    if text.len > 0 {
        vm.tell_left_out("Text");
    }
    Ok(())
}

fn placed(vm: &mut Vm<'_>) -> Step {
    vm.pop()?;
    shown(vm, 0)
}
