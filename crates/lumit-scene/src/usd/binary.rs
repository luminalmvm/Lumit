use std::rc::Rc;

use half::f16;

use super::layer::{Clock, Edit, Held, Layer, Link, Prop, Value, JOINS};
use super::package::Bytes;
use crate::files::Reader;
use crate::SceneError;

pub(super) const MAGIC: &[u8] = b"PXR-USDC";
const DEEPEST: usize = 256;
const NONE: u32 = u32::MAX;
const SHORTEST_PACKED: usize = 16;
const ARRAY: u64 = 1 << 63;
const INLINE: u64 = 1 << 62;
const SQUEEZED: u64 = 1 << 61;
const PLACE: u64 = (1 << 48) - 1;

mod kind {
    pub const BOOL: u8 = 1;
    pub const UCHAR: u8 = 2;
    pub const INT: u8 = 3;
    pub const UINT: u8 = 4;
    pub const INT64: u8 = 5;
    pub const UINT64: u8 = 6;
    pub const HALF: u8 = 7;
    pub const FLOAT: u8 = 8;
    pub const DOUBLE: u8 = 9;
    pub const STRING: u8 = 10;
    pub const TOKEN: u8 = 11;
    pub const ASSET: u8 = 12;
    pub const MATRIX2: u8 = 13;
    pub const MATRIX4: u8 = 15;
    pub const QUATD: u8 = 16;
    pub const QUATH: u8 = 18;
    pub const VEC2D: u8 = 19;
    pub const VEC4I: u8 = 30;
    pub const TOKENS: u8 = 41;
    pub const DOUBLES: u8 = 48;
    pub const STRINGS: u8 = 50;
    pub const BLOCKED: u8 = 51;
    pub const TIME: u8 = 56;
}

#[derive(Clone, Copy, PartialEq)]
enum Unit {
    Half,
    Float,
    Double,
    Int,
}

struct At<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> At<'a> {
    fn take(&mut self, size: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(size)?;
        let found = self.bytes.get(self.at..end)?;
        self.at = end;
        Some(found)
    }

    fn fixed<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    fn u32(&mut self) -> Option<u32> {
        self.fixed().map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Option<u64> {
        self.fixed().map(u64::from_le_bytes)
    }

    fn double(&mut self) -> Option<f64> {
        self.fixed().map(f64::from_le_bytes)
    }

    fn count(&mut self) -> Option<usize> {
        usize::try_from(self.u64()?).ok()
    }

    fn unit(&mut self, unit: Unit) -> Option<f64> {
        Some(match unit {
            Unit::Half => f16::from_le_bytes(self.fixed()?).into(),
            Unit::Float => f32::from_le_bytes(self.fixed()?).into(),
            Unit::Double => self.double()?,
            Unit::Int => i32::from_le_bytes(self.fixed()?).into(),
        })
    }

    fn follow(&mut self) -> Option<()> {
        let from = i64::try_from(self.at).ok()?;
        let by = i64::from_le_bytes(self.fixed()?);
        self.at = usize::try_from(from.checked_add(by)?).ok()?;
        Some(())
    }
}

#[derive(Clone, Copy)]
struct Step {
    above: u32,
    token: i32,
}

#[derive(Default)]
pub(super) struct Packed {
    bytes: Bytes,
    version: (u8, u8, u8),
    tokens: Vec<String>,
    strings: Vec<u32>,
    steps: Vec<Step>,
}

fn damaged(r: &Reader) -> SceneError {
    r.fail("the file is damaged")
}

fn unpack(r: &mut Reader, at: &mut At, most: usize) -> Result<Vec<u8>, SceneError> {
    let packed = at.count().and_then(|size| at.take(size));
    let Some((&0, packed)) = packed.and_then(<[u8]>::split_first) else {
        return Err(damaged(r));
    };
    let size = packed
        .len()
        .saturating_mul(255)
        .saturating_add(64)
        .min(most);
    r.take(size)?;
    let mut out = vec![0; size];
    let size = lz4_flex::block::decompress_into(packed, &mut out).map_err(|_| damaged(r))?;
    out.truncate(size);
    Ok(out)
}

fn whole(r: &mut Reader, at: &mut At, count: usize, wide: bool) -> Result<Vec<i64>, SceneError> {
    if count == 0 {
        return Ok(Vec::new());
    }
    let unit = if wide { 8 } else { 4 };
    let codes = count.div_ceil(4);
    let most = count.saturating_mul(unit).saturating_add(codes + unit);
    let packed = unpack(r, at, most)?;
    if packed.len() < codes.saturating_add(unit) {
        return Err(damaged(r));
    }
    r.take(count.saturating_mul(8))?;
    let mut values = At {
        bytes: &packed,
        at: 0,
    };
    let mut read = |size: usize, values: &mut At| {
        let bytes = values.take(size)?;
        let mut all = [if bytes.last()? & 0x80 != 0 { 0xff } else { 0 }; 8];
        all[..size].copy_from_slice(bytes);
        Some(i64::from_le_bytes(all))
    };
    let usual = read(unit, &mut values).unwrap_or(0);
    let codes = values.take(codes).unwrap_or_default();
    let mut last = 0i64;
    let mut out = Vec::with_capacity(count);
    for k in 0..count {
        let by = match codes[k / 4] >> (k % 4 * 2) & 3 {
            0 => Some(usual),
            code => read(unit >> (3 - code), &mut values),
        };
        last = last.wrapping_add(by.ok_or_else(|| damaged(r))?);
        out.push(last);
    }
    Ok(out)
}

pub(super) fn read(r: &mut Reader, bytes: Bytes) -> Result<Layer, SceneError> {
    let mut layer = Layer::new();
    let data = bytes.clone();
    let mut packed = Packed {
        bytes,
        ..Packed::default()
    };
    let mut at = At {
        bytes: &data,
        at: 8,
    };
    let head = at.fixed::<8>().zip(at.count());
    let Some(([major, minor, patch, ..], table)) = head else {
        return Err(damaged(r));
    };
    packed.version = (major, minor, patch);
    if packed.version < (0, 4, 0) || major > 0 {
        return Err(r.fail(format!(
            "its version, {major}.{minor}.{patch}, isn't one Lumit reads"
        )));
    }
    at.at = table;
    let count = at.count().filter(|&n| n < 64);
    let mut sections = Vec::new();
    for _ in 0..count.ok_or_else(|| damaged(r))? {
        let found = at.take(16).zip(at.count()).zip(at.u64());
        let ((name, start), _) = found.ok_or_else(|| damaged(r))?;
        sections.push((name, start));
    }
    let section = |name: &str| {
        let found = sections.iter().find(|s| {
            s.0.strip_prefix(name.as_bytes())
                .is_some_and(|rest| rest.first() == Some(&0))
        });
        At {
            bytes: &data,
            at: found.map_or(usize::MAX, |s| s.1),
        }
    };

    let mut at = section("TOKENS");
    let sizes = at.count().zip(at.count());
    let (count, size) = sizes.ok_or_else(|| damaged(r))?;
    let text = unpack(r, &mut at, size)?;
    r.take(count.min(text.len() + 1).saturating_mul(24))?;
    let texts = text.split(|&b| b == 0).take(count);
    packed.tokens = texts
        .map(|t| String::from_utf8_lossy(t).into_owned())
        .collect();

    let mut at = section("STRINGS");
    let count = at.count().unwrap_or(0);
    let bytes = at.take(count.saturating_mul(4)).unwrap_or_default();
    r.take(bytes.len())?;
    packed.strings = bytes
        .chunks_exact(4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect();

    let mut at = section("FIELDS");
    let count = at.count().ok_or_else(|| damaged(r))?;
    let names = whole(r, &mut at, count, false)?;
    let reps = unpack(r, &mut at, count.saturating_mul(8))?;
    let reps = reps.chunks_exact(8).map(|b| {
        let mut all = [0; 8];
        all.copy_from_slice(b);
        u64::from_le_bytes(all)
    });
    r.take(count.saturating_mul(16))?;
    let fields: Vec<(u32, u64)> = names.iter().map(|&n| n as u32).zip(reps).collect();

    let mut at = section("FIELDSETS");
    let count = at.count().ok_or_else(|| damaged(r))?;
    let sets = whole(r, &mut at, count, false)?;

    let places = packed.paths(r, &mut section("PATHS"), &mut layer)?;

    let mut at = section("SPECS");
    let count = at.count().ok_or_else(|| damaged(r))?;
    let paths = whole(r, &mut at, count, false)?;
    let runs = whole(r, &mut at, count, false)?;
    for (path, run) in paths.into_iter().zip(runs) {
        let place = usize::try_from(path).ok().and_then(|p| places.get(p));
        let run = usize::try_from(run).ok().and_then(|run| sets.get(run..));
        let (Some(&(spec, name)), Some(run)) = (place, run) else {
            return Err(damaged(r));
        };
        if spec == NONE {
            continue;
        }
        let size = run.iter().position(|&f| f as u32 == NONE);
        let run = &run[..size.unwrap_or(run.len())];
        r.step(1, run.len())?;
        let fields = run.iter().filter_map(|&f| fields.get(f as usize));
        let fields =
            fields.filter_map(|&(name, rep)| Some((packed.tokens.get(name as usize)?, rep)));
        if name == NONE {
            packed.prim(r, &mut layer, spec as usize, fields)?;
        } else if let Some(name) = packed.tokens.get(name as usize) {
            let made = packed.prop(r, fields)?;
            *layer.prop(r, spec as usize, name)? = made;
        }
    }
    layer.packed = Some(packed);
    Ok(layer)
}

impl Packed {
    fn paths(
        &mut self,
        r: &mut Reader,
        at: &mut At,
        layer: &mut Layer,
    ) -> Result<Vec<(u32, u32)>, SceneError> {
        let sizes = at.count().zip(at.count());
        let (slots, count) = sizes.ok_or_else(|| damaged(r))?;
        let order = whole(r, at, count, false)?;
        let names = whole(r, at, count, false)?;
        let jumps = whole(r, at, count, false)?;
        if slots > count.saturating_add(1) {
            return Err(damaged(r));
        }
        r.take(slots.saturating_mul(24))?;
        self.steps = vec![
            Step {
                above: NONE,
                token: 0
            };
            slots
        ];
        let mut places = vec![(NONE, NONE); slots];
        let mut seen = vec![false; count];
        let mut stack = vec![(0usize, NONE, 0usize)];
        while let Some((mut k, mut above, mut deep)) = stack.pop() {
            while k < count {
                r.step(1, 0)?;
                let slot = usize::try_from(order[k]).ok().filter(|&s| s < slots);
                let Some(slot) = slot.filter(|_| !seen[k]) else {
                    return Err(damaged(r));
                };
                if deep > DEEPEST {
                    return Err(r.too_large());
                }
                seen[k] = true;
                let token = names[k] as i32;
                self.steps[slot] = Step { above, token };
                places[slot] = if above == NONE {
                    (0, NONE)
                } else {
                    self.place(r, layer, places[above as usize], token)?
                };
                let jump = jumps[k];
                if jump > 0 {
                    let next = usize::try_from(jump).ok().and_then(|j| k.checked_add(j));
                    stack.push((next.ok_or_else(|| damaged(r))?, above, deep));
                }
                if jump > 0 || jump == -1 {
                    above = slot as u32;
                    deep += 1;
                } else if jump != 0 {
                    break;
                }
                k += 1;
            }
        }
        Ok(places)
    }

    fn place(
        &self,
        r: &mut Reader,
        layer: &mut Layer,
        (spec, prop): (u32, u32),
        token: i32,
    ) -> Result<(u32, u32), SceneError> {
        let name = self.tokens.get(token.unsigned_abs() as usize);
        let name = name.ok_or_else(|| damaged(r))?;
        let inner = name.starts_with('[') || name.ends_with("=}");
        Ok(if spec == NONE || prop != NONE || inner {
            (NONE, NONE)
        } else if token < 0 {
            (spec, token.unsigned_abs())
        } else {
            (layer.make(r, spec as usize, name)? as u32, NONE)
        })
    }

    fn token(&self, k: u32) -> String {
        self.tokens.get(k as usize).cloned().unwrap_or_default()
    }

    fn string(&self, k: u32) -> String {
        let token = self.strings.get(k as usize);
        token.map_or_else(String::new, |&t| self.token(t))
    }

    fn path(&self, k: u32) -> String {
        let mut names = Vec::new();
        let mut at = k;
        while let Some(step) = self.steps.get(at as usize) {
            if step.above == NONE || names.len() > DEEPEST * 2 {
                break;
            }
            let name = self.tokens.get(step.token.unsigned_abs() as usize);
            names.push((step.token < 0, name.map_or("", String::as_str)));
            at = step.above;
        }
        let mut path = String::new();
        for (prop, name) in names.into_iter().rev() {
            if !name.starts_with(['{', '[']) {
                path.push(if prop { '.' } else { '/' });
                path.push_str(name);
            }
        }
        path
    }

    fn at(&self, rep: u64) -> At<'_> {
        At {
            bytes: &self.bytes,
            at: usize::try_from(rep & PLACE).unwrap_or(usize::MAX),
        }
    }

    fn prim<'a>(
        &self,
        r: &mut Reader,
        layer: &mut Layer,
        at: usize,
        fields: impl Iterator<Item = (&'a String, u64)>,
    ) -> Result<(), SceneError> {
        layer.specs[at].given = true;
        for (name, rep) in fields {
            let join = JOINS.iter().position(|j| j.1 == name);
            if let Some(join) = join {
                self.links(r, &mut layer.specs[at].joins[join], rep)?;
                continue;
            }
            match name.as_str() {
                "variantSelection" => {
                    let mut from = self.at(rep);
                    for _ in 0..from.count().unwrap_or(0) {
                        let Some((set, chosen)) = from.u32().zip(from.u32()) else {
                            break;
                        };
                        r.take(64)?;
                        let pair = (self.string(set), self.string(chosen));
                        layer.specs[at].chosen.push(pair);
                    }
                }
                "subLayerOffsets" => {
                    let mut from = self.at(rep);
                    for k in 0..from.count().unwrap_or(0) {
                        let Some((offset, scale)) = from.double().zip(from.double()) else {
                            break;
                        };
                        r.take(64)?;
                        layer.beneath(k).1 = Clock::new(offset, scale);
                    }
                }
                "specifier" => {
                    layer.specs[at].defined = rep as u32 != 1;
                    layer.specs[at].class = rep as u32 == 2;
                }
                "typeName" => layer.specs[at].kind = self.token(rep as u32),
                "active" => layer.specs[at].active = Some(rep as u32 != 0),
                "subLayers" => {
                    let names = self.value(r, rep)?.map(|v| v.words()).unwrap_or_default();
                    for (k, name) in names.iter().enumerate() {
                        layer.beneath(k).0.clone_from(name);
                    }
                }
                _ if at == 0 => {
                    if let Some(value) = self.value(r, rep)? {
                        layer.tell(name, &value);
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn prop<'a>(
        &self,
        r: &mut Reader,
        fields: impl Iterator<Item = (&'a String, u64)>,
    ) -> Result<Prop, SceneError> {
        let mut made = Prop::default();
        for (name, rep) in fields {
            match name.as_str() {
                "typeName" => made.kind = self.token(rep as u32),
                "default" => made.value = Some(Held::Packed(rep)),
                "timeSamples" => made.samples = self.samples(r, rep)?,
                "interpolation" => made.spread = self.token(rep as u32),
                "elementSize" => made.each = rep as u32 as usize,
                "connectionPaths" | "targetPaths" => {
                    let mut list = Vec::new();
                    self.lists(r, rep, |r, from, edit| {
                        for _ in 0..from.count()? {
                            r.take(64).ok()?;
                            let path = self.path(from.u32()?);
                            r.take(path.len()).ok()?;
                            if !matches!(edit, Edit::Gone | Edit::Order) {
                                list.push(path);
                            }
                        }
                        Some(())
                    })?;
                    made.targets = Some(list);
                }
                _ => {}
            }
        }
        Ok(made)
    }

    fn lists(
        &self,
        r: &mut Reader,
        rep: u64,
        mut each: impl FnMut(&mut Reader, &mut At, Edit) -> Option<()>,
    ) -> Result<(), SceneError> {
        let mut from = self.at(rep);
        let Some([bits]) = from.fixed() else {
            return Ok(());
        };
        let edits = [
            (1, Edit::Whole),
            (2, Edit::Last),
            (5, Edit::First),
            (6, Edit::Last),
            (3, Edit::Gone),
            (4, Edit::Order),
        ];
        for (bit, edit) in edits {
            if bits >> bit & 1 == 1 && each(r, &mut from, edit).is_none() {
                r.take(0)?;
                return Err(damaged(r));
            }
        }
        Ok(())
    }

    fn links(
        &self,
        r: &mut Reader,
        list: &mut super::layer::List,
        rep: u64,
    ) -> Result<(), SceneError> {
        const PATHS: u8 = 34;
        const REFERENCES: u8 = 35;
        const PAYLOAD: u8 = 47;
        const PAYLOADS: u8 = 55;
        let kind = (rep >> 48) as u8;
        let link = |r: &mut Reader, from: &mut At| {
            r.take(160).ok()?;
            let asset = match kind {
                PATHS => String::new(),
                _ => self.string(from.u32()?),
            };
            let path = self.path(from.u32()?);
            r.take(asset.len() + path.len()).ok()?;
            let clock = if kind == REFERENCES || (kind != PATHS && self.version >= (0, 8, 0)) {
                Clock::new(from.double()?, from.double()?)
            } else {
                Clock::default()
            };
            if kind == REFERENCES {
                for _ in 0..from.count()? {
                    r.step(0, 1).ok()?;
                    from.u32()?;
                    from.follow()?;
                    from.u64()?;
                }
            }
            Some(Link { asset, path, clock })
        };
        match kind {
            PAYLOAD => {
                let found = link(r, &mut self.at(rep));
                list.add(Edit::Whole, found.into_iter().collect());
                Ok(())
            }
            PATHS | REFERENCES | PAYLOADS => {
                list.whole = self.at(rep).fixed::<1>().is_some_and(|b| b[0] & 1 == 1);
                self.lists(r, rep, |r, from, edit| {
                    let mut links = Vec::new();
                    for _ in 0..from.count()? {
                        links.push(link(r, from)?);
                    }
                    list.add(edit, links);
                    Some(())
                })
            }
            _ => Ok(()),
        }
    }

    fn samples(&self, r: &mut Reader, rep: u64) -> Result<Vec<(f64, Held)>, SceneError> {
        let mut at = self.at(rep);
        let times = at.follow().and_then(|()| at.u64());
        let Some(times) = times.filter(|&t| t & INLINE == 0) else {
            return Err(damaged(r));
        };
        let times = self.doubles(r, times)?;
        let count = at.follow().and_then(|()| at.count());
        if count != Some(times.len()) {
            return Err(damaged(r));
        }
        r.take(times.len().saturating_mul(48))?;
        let mut out = Vec::with_capacity(times.len());
        for time in times {
            let rep = at.u64().ok_or_else(|| damaged(r))?;
            out.push((time, Held::Packed(rep)));
        }
        out.retain(|s| s.0.is_finite());
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        Ok(out)
    }

    fn doubles(&self, r: &mut Reader, rep: u64) -> Result<Vec<f64>, SceneError> {
        match (rep >> 48) as u8 {
            kind::DOUBLES | kind::DOUBLE | kind::TIME => {
                let (at, count, squeezed) = self.array(r, rep, true)?;
                self.units(r, at, count, Unit::Double, squeezed)
            }
            _ => Err(damaged(r)),
        }
    }

    fn array(
        &self,
        r: &Reader,
        rep: u64,
        squeezes: bool,
    ) -> Result<(At<'_>, usize, bool), SceneError> {
        let mut at = self.at(rep);
        if rep & PLACE == 0 {
            return Ok((at, 0, false));
        }
        if self.version < (0, 5, 0) {
            at.u32();
        }
        let count = if self.version < (0, 7, 0) {
            at.u32().map(|n| n as usize)
        } else {
            at.count()
        };
        let count = count.ok_or_else(|| damaged(r))?;
        let squeezed = squeezes && rep & SQUEEZED != 0 && count >= SHORTEST_PACKED;
        Ok((at, count, squeezed))
    }

    fn units(
        &self,
        r: &mut Reader,
        mut at: At,
        count: usize,
        unit: Unit,
        squeezed: bool,
    ) -> Result<Vec<f64>, SceneError> {
        let size = match unit {
            Unit::Half => 2,
            Unit::Double => 8,
            _ => 4,
        };
        let many = |r: &mut Reader, at: &mut At, count: usize| {
            let bytes = at.take(count.saturating_mul(size));
            let bytes = bytes.ok_or_else(|| damaged(r))?;
            r.take(count.saturating_mul(8))?;
            let mut all = At { bytes, at: 0 };
            Ok((0..count).map_while(|_| all.unit(unit)).collect())
        };
        if !squeezed {
            return many(r, &mut at, count);
        }
        match at.fixed() {
            Some(b"i") => {
                let whole = whole(r, &mut at, count, false)?;
                Ok(whole.into_iter().map(|n| f64::from(n as i32)).collect())
            }
            Some(b"t") => {
                let size = at.u32().unwrap_or(0) as usize;
                let table: Vec<f64> = many(r, &mut at, size)?;
                let order = whole(r, &mut at, count, false)?;
                let found = order
                    .into_iter()
                    .map(|k| table.get(k as u32 as usize).copied());
                found.collect::<Option<_>>().ok_or_else(|| damaged(r))
            }
            _ => Err(damaged(r)),
        }
    }

    pub fn value(&self, r: &mut Reader, rep: u64) -> Result<Option<Value>, SceneError> {
        use kind::*;
        let ty = (rep >> 48) as u8;
        let (many, inline) = (rep & ARRAY != 0, rep & INLINE != 0);
        let small = rep as u32;
        let one = |n: f64| Ok(Some(Value::Numbers(Rc::new(vec![n]))));
        let words = |words: Vec<String>| Ok(Some(Value::Words(Rc::new(words))));
        match ty {
            BLOCKED => Ok(Some(Value::Blocked)),
            STRING | TOKEN | ASSET if many => {
                let (mut at, count, _) = self.array(r, rep, false)?;
                let bytes = at.take(count.saturating_mul(4));
                let bytes = bytes.ok_or_else(|| damaged(r))?;
                self.names(r, bytes, ty != TOKEN).and_then(words)
            }
            TOKENS | STRINGS => {
                let mut at = self.at(rep);
                let count = at.count().unwrap_or(0);
                let bytes = at.take(count.saturating_mul(4));
                let bytes = bytes.ok_or_else(|| damaged(r))?;
                self.names(r, bytes, ty == STRINGS).and_then(words)
            }
            STRING => words(vec![self.string(small)]),
            TOKEN | ASSET => words(vec![self.token(small)]),
            INT | UINT | INT64 | UINT64 if many => {
                let wide = ty >= INT64;
                let (mut at, count, squeezed) = self.array(r, rep, true)?;
                let found: Vec<i32> = if squeezed {
                    let found = whole(r, &mut at, count, wide)?;
                    found.into_iter().map(|n| n as i32).collect()
                } else {
                    let size = if wide { 8 } else { 4 };
                    let bytes = at.take(count.saturating_mul(size));
                    let bytes = bytes.ok_or_else(|| damaged(r))?;
                    r.take(count.saturating_mul(4))?;
                    let each = bytes.chunks_exact(size);
                    each.map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                        .collect()
                };
                Ok(Some(Value::Whole(Rc::new(found))))
            }
            BOOL | UCHAR if !many => one(f64::from(small as u8)),
            INT | INT64 | UINT64 if inline => one(f64::from(small as i32)),
            UINT if inline => one(f64::from(small)),
            INT64 | UINT64 => {
                let found = self.at(rep).u64().ok_or_else(|| damaged(r))?;
                one(found as i64 as f64)
            }
            HALF if inline => one(f16::from_bits(small as u16).into()),
            FLOAT | DOUBLE | TIME if inline => one(f32::from_bits(small).into()),
            DOUBLES => self.list(r, rep, (Unit::Double, 1), true),
            HALF | FLOAT | DOUBLE | TIME => {
                let unit = match ty {
                    HALF => Unit::Half,
                    FLOAT => Unit::Float,
                    _ => Unit::Double,
                };
                self.list(r, rep, (unit, 1), many)
            }
            MATRIX2..=MATRIX4 => {
                let n = usize::from(ty - MATRIX2) + 2;
                if inline && !many {
                    let mut all = vec![0.0; n * n];
                    for (k, b) in small.to_le_bytes().into_iter().take(n).enumerate() {
                        all[k * n + k] = f64::from(b as i8);
                    }
                    return Ok(Some(Value::Numbers(Rc::new(all))));
                }
                self.list(r, rep, (Unit::Double, n * n), many)
            }
            QUATD..=QUATH => {
                let unit = [Unit::Double, Unit::Float, Unit::Half][usize::from(ty - QUATD)];
                let found = self.list(r, rep, (unit, 4), many)?;
                Ok(found.map(|v| match v {
                    Value::Numbers(v) => {
                        let turned = v.chunks_exact(4).flat_map(|q| [q[3], q[0], q[1], q[2]]);
                        Value::Numbers(Rc::new(turned.collect()))
                    }
                    Value::Floats(v) => {
                        let turned = v.chunks_exact(4).flat_map(|q| [q[3], q[0], q[1], q[2]]);
                        Value::Floats(Rc::new(turned.collect()))
                    }
                    other => other,
                }))
            }
            VEC2D..=VEC4I => {
                let k = usize::from(ty - VEC2D);
                let unit = [Unit::Double, Unit::Float, Unit::Half, Unit::Int][k % 4];
                let n = k / 4 + 2;
                if inline && !many {
                    let bytes = small.to_le_bytes();
                    let all: Vec<f64> = if unit == Unit::Half && n == 2 {
                        let half = |k: usize| f16::from_le_bytes([bytes[k], bytes[k + 1]]).into();
                        vec![half(0), half(2)]
                    } else {
                        bytes[..n].iter().map(|&b| f64::from(b as i8)).collect()
                    };
                    return Ok(Some(Value::Numbers(Rc::new(all))));
                }
                self.list(r, rep, (unit, n), many)
            }
            _ => Ok(None),
        }
    }

    fn list(
        &self,
        r: &mut Reader,
        rep: u64,
        (unit, width): (Unit, usize),
        many: bool,
    ) -> Result<Option<Value>, SceneError> {
        if !many {
            let found = self.units(r, self.at(rep), width, unit, false)?;
            return Ok(Some(Value::Numbers(Rc::new(found))));
        }
        let (mut at, count, squeezed) = self.array(r, rep, width == 1)?;
        let count = count.saturating_mul(width);
        if unit == Unit::Float && !squeezed {
            let bytes = at.take(count.saturating_mul(4));
            let bytes = bytes.ok_or_else(|| damaged(r))?;
            r.take(bytes.len())?;
            let each = bytes.chunks_exact(4);
            let each = each.map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
            return Ok(Some(Value::Floats(Rc::new(each.collect()))));
        }
        let found = self.units(r, at, count, unit, squeezed)?;
        let found = found.into_iter().map(|v| v as f32).collect();
        Ok(Some(Value::Floats(Rc::new(found))))
    }

    fn names(
        &self,
        r: &mut Reader,
        bytes: &[u8],
        strings: bool,
    ) -> Result<Vec<String>, SceneError> {
        let mut out = Vec::new();
        for b in bytes.chunks_exact(4) {
            let k = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            let name = if strings {
                self.string(k)
            } else {
                self.token(k)
            };
            r.take(24 + name.len())?;
            out.push(name);
        }
        Ok(out)
    }
}
