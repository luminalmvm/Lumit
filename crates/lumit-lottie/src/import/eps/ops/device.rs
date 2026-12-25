use super::super::object::{Entries, Kind, Obj, Span};
use super::super::state::{Path, State};
use super::super::vm::{Halt, Op, Step, Vm};
use super::path::narrow;
use super::text::find_font;

pub(super) const OPS: &[(&str, Op)] = &[
    ("showpage", |vm| {
        vm.paged |= !vm.art.is_empty();
        vm.gs = State {
            font: vm.gs.font,
            ..State::new()
        };
        Ok(())
    }),
    ("copypage", |_| Ok(())),
    ("setpagedevice", |vm| vm.pop_dict().map(|_| ())),
    ("currentpagedevice", |vm| {
        let made = vm.new_dict(Entries::new())?;
        if let Kind::Dict(d) = made {
            let [x, y, right, top] = vm.page;
            let size = vm.numbers(&[right - x, top - y])?;
            vm.put_named(d, "PageSize", size)?;
        }
        vm.push_kind(made)
    }),
    ("nulldevice", |vm| narrow(vm, Path::default(), false)),
    ("setscreen", |vm| drop_many(vm, 3)),
    ("currentscreen", |vm| screens(vm, 1)),
    ("setcolorscreen", |vm| drop_many(vm, 12)),
    ("currentcolorscreen", |vm| screens(vm, 4)),
    ("settransfer", |vm| transfer(vm, 1)),
    ("currenttransfer", |vm| procs(vm, 1)),
    ("setcolortransfer", |vm| transfer(vm, 4)),
    ("currentcolortransfer", |vm| procs(vm, 4)),
    ("sethalftone", |vm| drop_many(vm, 1)),
    ("currenthalftone", |vm| {
        let made = vm.new_dict(Entries::new())?;
        if let Kind::Dict(d) = made {
            vm.put_named(d, "HalftoneType", Kind::Int(1))?;
        }
        vm.push_kind(made)
    }),
    ("sethalftonephase", |vm| drop_many(vm, 2)),
    ("currenthalftonephase", |vm| {
        vm.push_int(0)?;
        vm.push_int(0)
    }),
    ("setblackgeneration", |vm| drop_many(vm, 1)),
    ("currentblackgeneration", |vm| procs(vm, 1)),
    ("setundercolorremoval", |vm| drop_many(vm, 1)),
    ("currentundercolorremoval", |vm| procs(vm, 1)),
    ("setcolorrendering", |vm| drop_many(vm, 1)),
    ("currentcolorrendering", new_dict),
    ("setsmoothness", |vm| drop_many(vm, 1)),
    ("currentsmoothness", |vm| vm.push_real(0.02)),
    ("findresource", |vm| {
        let (kind, name) = (vm.pop()?, vm.pop()?);
        if is(vm, kind, b"Font") {
            return find_font(vm, name);
        }
        let at = (vm.key(kind)?, vm.key(name)?);
        if let Some(found) = vm.resources.get(&at).copied() {
            return vm.push(found);
        }
        if is(vm, kind, b"Category") || is(vm, name, b"FontSetInit") {
            return new_dict(vm);
        }
        if is(vm, kind, b"Encoding") {
            return encoding(vm);
        }
        Err(Halt::Err("undefinedresource"))
    }),
    ("findencoding", |vm| {
        vm.pop()?;
        encoding(vm)
    }),
    ("defineresource", |vm| {
        let (kind, value, name) = (vm.pop()?, vm.pop()?, vm.pop()?);
        if is(vm, kind, b"Font") {
            let fonts = vm.fonts;
            vm.put(fonts, name, value)?;
        }
        let at = (vm.key(kind)?, vm.key(name)?);
        vm.take(96)?;
        vm.resources.insert(at, value);
        vm.push(value)
    }),
    ("undefineresource", |vm| {
        let (kind, name) = (vm.pop()?, vm.pop()?);
        let at = (vm.key(kind)?, vm.key(name)?);
        vm.resources.remove(&at);
        Ok(())
    }),
    ("resourcestatus", |vm| {
        let (kind, name) = (vm.pop()?, vm.pop()?);
        let at = (vm.key(kind)?, vm.key(name)?);
        let found = is(vm, kind, b"FontType") || vm.resources.contains_key(&at);
        if found {
            vm.push_int(0)?;
            vm.push_int(0)?;
        }
        vm.push_kind(Kind::Bool(found))
    }),
    ("resourceforall", |vm| drop_many(vm, 4)),
    ("currentglobal", |vm| vm.push_kind(Kind::Bool(false))),
    ("setglobal", |vm| drop_many(vm, 1)),
    ("currentshared", |vm| vm.push_kind(Kind::Bool(false))),
    ("setshared", |vm| drop_many(vm, 1)),
    ("vmstatus", |vm| {
        vm.push_int(0)?;
        vm.push_int(0)?;
        vm.push_int(1 << 28)
    }),
    ("vmreclaim", |vm| drop_many(vm, 1)),
    ("setvmthreshold", |vm| drop_many(vm, 1)),
    ("startjob", |vm| {
        drop_many(vm, 2)?;
        vm.push_kind(Kind::Bool(false))
    }),
    ("exitserver", |vm| drop_many(vm, 1)),
    ("usertime", |vm| vm.push_int(0)),
    ("realtime", |vm| vm.push_int(0)),
    ("internaldict", |vm| {
        vm.pop()?;
        if let Some(held) = vm.get(vm.errors, "internaldict") {
            return vm.push(held);
        }
        let made = vm.new_dict(Entries::new())?;
        vm.put_named(vm.errors, "internaldict", made)?;
        vm.push_kind(made)
    }),
    ("setuserparams", |vm| drop_many(vm, 1)),
    ("currentuserparams", params),
    ("setsystemparams", |vm| drop_many(vm, 1)),
    ("currentsystemparams", params),
    ("setdevparams", |vm| drop_many(vm, 2)),
    ("currentdevparams", |vm| {
        vm.pop()?;
        new_dict(vm)
    }),
];

pub(super) fn drop_many(vm: &mut Vm<'_>, n: usize) -> Step {
    vm.need(n)?;
    vm.stack.truncate(vm.stack.len() - n);
    Ok(())
}

pub(super) fn new_dict(vm: &mut Vm<'_>) -> Step {
    let made = vm.new_dict(Entries::new())?;
    vm.push_kind(made)
}

fn params(vm: &mut Vm<'_>) -> Step {
    let made = vm.new_dict(Entries::new())?;
    if let Kind::Dict(d) = made {
        for name in [
            "MaxPatternItem",
            "MaxPatternCache",
            "MaxFormItem",
            "MaxFormCache",
            "MaxScreenItem",
            "MaxUPathItem",
            "MaxFontItem",
            "MaxFontCache",
            "MaxLocalVM",
        ] {
            vm.put_named(d, name, Kind::Int(1 << 20))?;
        }
    }
    vm.push_kind(made)
}

fn is(vm: &Vm<'_>, obj: Obj, name: &[u8]) -> bool {
    matches!(obj.kind, Kind::Name(n) if vm.arena.text(n) == name)
}

fn encoding(vm: &mut Vm<'_>) -> Step {
    let held = vm.get(vm.system, "StandardEncoding");
    vm.push(held.unwrap_or(Obj::NULL))
}

fn procs(vm: &mut Vm<'_>, n: usize) -> Step {
    for _ in 0..n {
        let made = vm.new_array(Vec::new())?;
        vm.push(Obj::run(made))?;
    }
    Ok(())
}

fn screens(vm: &mut Vm<'_>, n: usize) -> Step {
    for _ in 0..n {
        vm.push_int(60)?;
        vm.push_int(45)?;
        procs(vm, 1)?;
    }
    Ok(())
}

fn transfer(vm: &mut Vm<'_>, n: usize) -> Step {
    for _ in 0..n {
        if !matches!(vm.pop()?.kind, Kind::Array(Span { len: 0, .. })) {
            vm.tell_left_out("Transfer function");
        }
    }
    Ok(())
}
