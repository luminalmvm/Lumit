use super::object::{Entries, Kind, Obj};
use super::vm::{Op, Vm};

mod control;
mod data;
mod device;
mod draw;
mod numbers;
mod path;
mod text;

type Table = &'static [(&'static str, Op)];

const TABLES: [Table; 7] = [
    numbers::OPS,
    data::OPS,
    control::OPS,
    path::OPS,
    draw::OPS,
    device::OPS,
    text::OPS,
];

const ERRORS: [&str; 24] = [
    "configurationerror",
    "dictfull",
    "dictstackoverflow",
    "dictstackunderflow",
    "execstackoverflow",
    "interrupt",
    "invalidaccess",
    "invalidexit",
    "invalidfileaccess",
    "invalidfont",
    "invalidrestore",
    "ioerror",
    "limitcheck",
    "nocurrentpoint",
    "rangecheck",
    "stackoverflow",
    "stackunderflow",
    "syntaxerror",
    "timeout",
    "typecheck",
    "undefined",
    "undefinedfilename",
    "undefinedresource",
    "undefinedresult",
];

pub(super) fn find(op: u16) -> Op {
    let mut n = usize::from(op);
    for table in TABLES {
        if let Some((_, op)) = table.get(n) {
            return *op;
        }
        n -= table.len();
    }
    |_| Ok(())
}

pub(super) fn name(op: u16) -> &'static str {
    let mut all = TABLES.iter().copied().flatten();
    all.nth(usize::from(op)).map_or("", |(name, _)| *name)
}

pub(super) fn install(vm: &mut Vm<'_>, global: u32) {
    let mut entries = Entries::new();
    let mut put = |vm: &mut Vm<'_>, name: &str, obj: Obj| {
        let name = Obj::of(Kind::Name(vm.arena.name(name.as_bytes())));
        if let Some(key) = vm.arena.key(name) {
            entries.insert(key, obj);
        }
    };
    for (n, (name, _)) in TABLES.iter().copied().flatten().enumerate() {
        let op = Kind::Op(u16::try_from(n).unwrap_or(u16::MAX));
        put(vm, name, Obj::run(op));
    }
    for (name, dict) in [
        ("systemdict", vm.system),
        ("globaldict", global),
        ("userdict", vm.user),
        ("errordict", vm.errors),
        ("$error", vm.errors),
        ("FontDirectory", vm.fonts),
        ("GlobalFontDirectory", vm.fonts),
    ] {
        put(vm, name, Obj::of(Kind::Dict(dict)));
    }
    for name in ["statusdict", "serverdict"] {
        let made = vm.arena.dict(Entries::new());
        put(vm, name, Obj::of(Kind::Dict(made)));
    }
    let blank = Obj::of(Kind::Name(vm.arena.name(b".notdef")));
    for name in ["StandardEncoding", "ISOLatin1Encoding"] {
        let made = vm.arena.array(vec![blank; 256]);
        put(vm, name, Obj::of(Kind::Array(made)));
    }
    put(vm, "true", Obj::of(Kind::Bool(true)));
    put(vm, "false", Obj::of(Kind::Bool(false)));
    put(vm, "null", Obj::NULL);
    put(vm, "languagelevel", Obj::of(Kind::Int(3)));
    put(vm, "revision", Obj::of(Kind::Int(1)));
    put(vm, "serialnumber", Obj::of(Kind::Int(0)));
    for (name, text) in [("version", "3010"), ("product", "Lumit")] {
        let made = vm.arena.string(text.as_bytes().to_vec());
        put(vm, name, Obj::of(Kind::Str(made)));
    }
    let mut errors = Entries::new();
    let mut hold = |vm: &mut Vm<'_>, name: &str, obj: Option<Obj>| {
        let name = Obj::of(Kind::Name(vm.arena.name(name.as_bytes())));
        if let Some((key, obj)) = vm.arena.key(name).zip(obj) {
            errors.insert(key, obj);
        }
    };
    let op = |vm: &mut Vm<'_>, name: &str| {
        let name = Obj::of(Kind::Name(vm.arena.name(name.as_bytes())));
        let key = vm.arena.key(name)?;
        entries.get(&key).copied()
    };
    let (stop, handle) = (op(vm, "stop"), op(vm, "handleerror"));
    for name in ERRORS {
        hold(vm, name, stop);
    }
    hold(vm, "handleerror", handle);
    hold(vm, "newerror", Some(Obj::of(Kind::Bool(false))));
    for name in [
        "errorname",
        "command",
        "errorinfo",
        "ostack",
        "estack",
        "dstack",
    ] {
        hold(vm, name, Some(Obj::NULL));
    }
    if let Some(slot) = vm.arena.entries_mut(vm.errors) {
        *slot = errors;
    }
    if let Some(slot) = vm.arena.entries_mut(vm.system) {
        *slot = entries;
    }
}
