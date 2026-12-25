use std::borrow::Cow;
use std::io::Read;

use glam::{DAffine3, DMat3, DVec3};
use half::f16;

const ZIP: u32 = 1;
const ACTIVE_ONLY: u32 = 2;
const BLOSC: u32 = 4;

const DAMAGED: &str = "the file is damaged";

struct Bytes<'a> {
    all: &'a [u8],
    at: usize,
}

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(n)?;
        let got = self.all.get(self.at..end)?;
        self.at = end;
        Some(got)
    }

    fn fixed<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    fn byte(&mut self) -> Option<u8> {
        self.fixed().map(u8::from_le_bytes)
    }

    fn u32(&mut self) -> Option<u32> {
        self.fixed().map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Option<u64> {
        self.fixed().map(u64::from_le_bytes)
    }

    fn cell(&mut self) -> Option<[i64; 3]> {
        let mut one = || self.fixed().map(|b| i64::from(i32::from_le_bytes(b)));
        Some([one()?, one()?, one()?])
    }

    fn name(&mut self) -> Option<String> {
        let long = self.u32()? as usize;
        Some(String::from_utf8_lossy(self.take(long)?).into_owned())
    }

    fn skip_notes(&mut self) -> Option<()> {
        for _ in 0..self.u32()? {
            self.name()?;
            self.name()?;
            self.name()?;
        }
        Some(())
    }

    fn mask(&mut self, cells: usize) -> Option<Vec<u64>> {
        let words = self.take(cells / 8)?.chunks_exact(8);
        Some(
            words
                .map(|w| w.iter().rev().fold(0, |n, b| (n << 8) | u64::from(*b)))
                .collect(),
        )
    }

    fn place(&mut self) -> Result<DAffine3, &'static str> {
        let kind = self.name().ok_or(DAMAGED)?;
        let count = match kind.as_str() {
            "UniformScaleMap" | "ScaleMap" => 15,
            "UniformScaleTranslateMap" | "ScaleTranslateMap" => 18,
            "TranslationMap" => 3,
            "AffineMap" | "UnitaryMap" => 16,
            _ => return Err("its cells narrow towards a camera, which isn't read"),
        };
        let raw = self.take(count * 8).ok_or(DAMAGED)?.chunks_exact(8);
        let n: Vec<f64> = raw
            .filter_map(|b| b.try_into().ok().map(f64::from_le_bytes))
            .collect();
        let three = |k: usize| DVec3::new(n[k], n[k + 1], n[k + 2]);
        let (turn, shift) = match count {
            15 => (DMat3::from_diagonal(three(0)), DVec3::ZERO),
            18 => (DMat3::from_diagonal(three(3)), three(0)),
            3 => (DMat3::IDENTITY, three(0)),
            _ => (DMat3::from_cols(three(0), three(4), three(8)), three(12)),
        };
        let place = DAffine3::from_mat3_translation(turn, shift);
        if place.is_finite() && place.inverse().is_finite() {
            Ok(place)
        } else {
            Err(DAMAGED)
        }
    }
}

struct Listed {
    name: String,
    kind: String,
    parent: String,
    grid: usize,
    blocks: usize,
}

impl Listed {
    fn number(&self) -> &str {
        self.kind.trim_end_matches("_HalfFloat")
    }
}

pub(super) struct File {
    bytes: Vec<u8>,
    version: u32,
    packing: u32,
    grids: Vec<Listed>,
}

#[derive(Clone, Copy)]
struct Packed {
    version: u32,
    packing: u32,
    half: bool,
    wide: usize,
}

struct Leaf {
    at: [i64; 3],
    on: Vec<u64>,
    values: Vec<f16>,
}

pub(super) struct Grid {
    pub(super) place: DAffine3,
    leaves: Vec<Leaf>,
    tiles: Vec<([i64; 3], f16, i64)>,
}

impl Grid {
    pub(super) fn each(&self, f: &mut dyn FnMut([i64; 3], f32, i64)) {
        for (at, v, wide) in &self.tiles {
            f(*at, v.to_f32(), *wide);
        }
        for leaf in &self.leaves {
            for (i, v) in ones(&leaf.on).zip(&leaf.values) {
                f(inside(leaf.at, i, 3, 1), v.to_f32(), 1);
            }
        }
    }
}

fn ones(mask: &[u64]) -> impl Iterator<Item = usize> + '_ {
    mask.iter().enumerate().flat_map(|(k, word)| {
        let left = std::iter::successors(Some(*word), |w| Some(w & (w.wrapping_sub(1))));
        left.take_while(|w| *w != 0)
            .map(move |w| k * 64 + w.trailing_zeros() as usize)
    })
}

fn inside(at: [i64; 3], i: usize, bits: usize, wide: i64) -> [i64; 3] {
    let low = (1 << bits) - 1;
    let by = [i >> (2 * bits), (i >> bits) & low, i & low];
    [0, 1, 2].map(|k| at[k] + by[k] as i64 * wide)
}

impl File {
    pub(super) fn open(bytes: Vec<u8>) -> Result<Self, String> {
        let mut r = Bytes { all: &bytes, at: 0 };
        if r.u64() != Some(0x5644_4220) {
            return Err("it isn't an OpenVDB file".to_owned());
        }
        let version = r.u32().ok_or(DAMAGED)?;
        if version < 218 {
            return Err("it was saved by a version of OpenVDB too old to read".to_owned());
        }
        let (packing, grids) = Self::listed(&mut r, version).ok_or(DAMAGED)?;
        Ok(Self {
            bytes,
            version,
            packing,
            grids,
        })
    }

    fn listed(r: &mut Bytes<'_>, version: u32) -> Option<(u32, Vec<Listed>)> {
        r.take(9)?;
        let packing = match version {
            220..222 => u32::from(r.byte()?).min(ZIP),
            _ => ZIP | ACTIVE_ONLY,
        };
        r.take(36)?;
        r.skip_notes()?;
        let mut grids = Vec::new();
        for _ in 0..r.u32()? {
            let (name, kind, parent) = (r.name()?, r.name()?, r.name()?);
            let mut offset = || r.u64().and_then(|n| usize::try_from(n).ok());
            let (grid, blocks, end) = (offset()?, offset()?, offset()?);
            grids.push(Listed {
                name,
                kind,
                parent,
                grid,
                blocks,
            });
            if end < r.at {
                return None;
            }
            r.at = end;
        }
        Some((packing, grids))
    }

    fn readable(&self) -> impl Iterator<Item = &Listed> {
        let kinds = ["Tree_float_5_4_3", "Tree_double_5_4_3"];
        self.grids
            .iter()
            .filter(move |g| kinds.contains(&g.number()))
    }

    pub(super) fn named(&self, names: &[&str]) -> Option<&str> {
        let title = |g: &Listed| g.name.split('\u{1e}').next().map(str::to_ascii_lowercase);
        names
            .iter()
            .find_map(|n| self.readable().find(|g| title(g).as_deref() == Some(*n)))
            .map(|g| g.name.as_str())
    }

    pub(super) fn first(&self) -> Option<&str> {
        self.readable().map(|g| g.name.as_str()).min()
    }

    fn at(&self, g: &Listed) -> Option<(u32, Bytes<'_>)> {
        let mut r = Bytes {
            all: &self.bytes,
            at: g.grid,
        };
        let packing = match self.version {
            222.. => r.u32()?,
            _ => self.packing,
        };
        r.skip_notes()?;
        Some((packing, r))
    }

    pub(super) fn grid(&self, name: &str) -> Result<Grid, String> {
        let called = |name: &str| self.grids.iter().find(|g| g.name == name).ok_or(DAMAGED);
        let g = called(name)?;
        let (packing, mut r) = self.at(g).ok_or(DAMAGED)?;
        let place = r.place()?;
        let (tree, packing, mut r) = if g.parent.is_empty() {
            (g, packing, r)
        } else {
            let tree = called(&g.parent)?;
            let (packing, mut r) = self.at(tree).ok_or(DAMAGED)?;
            r.place()?;
            (tree, packing, r)
        };
        let packed = Packed {
            version: self.version,
            packing,
            half: tree.kind != tree.number(),
            wide: if tree.kind.contains("double") { 8 } else { 4 },
        };
        let mut grid = Grid {
            place,
            leaves: Vec::new(),
            tiles: Vec::new(),
        };
        r.tree(packed, tree.blocks, &mut grid).ok_or(DAMAGED)?;
        Ok(grid)
    }
}

impl Bytes<'_> {
    fn tree(&mut self, f: Packed, blocks: usize, grid: &mut Grid) -> Option<()> {
        if self.u32()? != 1 {
            return None;
        }
        self.take(f.wide)?;
        let (tiles, nodes) = (self.u32()?, self.u32()?);
        for _ in 0..tiles {
            let at = self.cell()?;
            let v = numbers(self.take(f.wide)?, f.wide).next()?;
            if self.byte()? != 0 {
                grid.tiles.push((at, v, 1 << 12));
            }
        }
        for _ in 0..nodes {
            let at = self.cell()?;
            self.node(f, at, (5, 1 << 7), grid)?;
        }
        self.at = blocks;
        for leaf in &mut grid.leaves {
            leaf.on = self.mask(512)?;
            if f.version < 222 {
                self.take(13)?;
            }
            leaf.values = self.values(f, &leaf.on, 512, |i| i)?;
        }
        Some(())
    }

    fn node(
        &mut self,
        f: Packed,
        at: [i64; 3],
        (bits, wide): (usize, i64),
        grid: &mut Grid,
    ) -> Option<()> {
        let cells = 1 << (3 * bits);
        let (below, on) = (self.mask(cells)?, self.mask(cells)?);
        let values = if f.version < 222 {
            let own: Vec<u64> = below.iter().map(|w| !w).collect();
            let mut slots = vec![0; cells];
            let count = ones(&own).enumerate().map(|(k, i)| slots[i] = k).count();
            self.values(f, &on, count, |i| slots[i])?
        } else {
            self.values(f, &on, cells, |i| i)?
        };
        for (i, v) in ones(&on).zip(values) {
            grid.tiles.push((inside(at, i, bits, wide), v, wide));
        }
        for i in ones(&below) {
            let at = inside(at, i, bits, wide);
            if wide > 8 {
                self.node(f, at, (4, 8), grid)?;
            } else {
                self.take(64)?;
                grid.leaves.push(Leaf {
                    at,
                    on: Vec::new(),
                    values: Vec::new(),
                });
            }
        }
        Some(())
    }

    fn values(
        &mut self,
        f: Packed,
        on: &[u64],
        cells: usize,
        slot: impl Fn(usize) -> usize,
    ) -> Option<Vec<f16>> {
        let how = if f.version < 222 { 6 } else { self.byte()? };
        let spare = match how {
            2 | 4 => f.wide,
            5 => f.wide * 2,
            0..=6 => 0,
            _ => return None,
        };
        self.take(spare)?;
        if matches!(how, 3..=5) {
            self.take(on.len() * 8)?;
        }
        let only = f.packing & ACTIVE_ONLY != 0 && how != 6;
        let count = if only { ones(on).count() } else { cells };
        let wide = if f.half { 2 } else { f.wide };
        if f.half && count == 0 {
            return Some(Vec::new());
        }
        let raw = self.unpacked(f.packing, count * wide)?;
        let all: Vec<f16> = numbers(&raw, wide).collect();
        if only {
            return Some(all);
        }
        ones(on).map(|i| all.get(slot(i)).copied()).collect()
    }

    fn unpacked(&mut self, packing: u32, want: usize) -> Option<Cow<'_, [u8]>> {
        let raw = if packing & (ZIP | BLOSC) == 0 {
            Cow::Borrowed(self.take(want)?)
        } else {
            let long = i64::from_le_bytes(self.fixed()?);
            let held = self.take(usize::try_from(long.unsigned_abs()).ok()?)?;
            if long <= 0 {
                Cow::Borrowed(held)
            } else if want == 0 {
                Cow::Borrowed(&[][..])
            } else if packing & BLOSC != 0 {
                Cow::Owned(blosc(held, want)?)
            } else {
                let mut out = Vec::with_capacity(want);
                let mut read = flate2::read::ZlibDecoder::new(held).take(want as u64);
                read.read_to_end(&mut out).ok()?;
                Cow::Owned(out)
            }
        };
        (raw.len() == want).then_some(raw)
    }
}

fn numbers(raw: &[u8], wide: usize) -> impl Iterator<Item = f16> + '_ {
    raw.chunks_exact(wide).map(|b| match *b {
        [a, b] => f16::from_le_bytes([a, b]),
        [a, b, c, d] => f16::from_f32(f32::from_le_bytes([a, b, c, d])),
        _ => f16::from_f64(b.try_into().map_or(0.0, f64::from_le_bytes)),
    })
}

fn blosc(z: &[u8], want: usize) -> Option<Vec<u8>> {
    let word = |at: usize| Some(u32::from_le_bytes(z.get(at..at + 4)?.try_into().ok()?) as usize);
    let flags = *z.get(2)?;
    let (shuffled, stored, lz4) = (flags & 1 != 0, flags & 2 != 0, flags >> 5 == 1);
    let (wide, block) = (usize::from(*z.get(3)?).max(1), word(8)?);
    if word(4)? != want {
        return None;
    }
    if stored {
        return z.get(16..16 + want).map(<[u8]>::to_vec);
    }
    if !lz4 || flags & 4 != 0 || block == 0 {
        return None;
    }
    let mut out = vec![0; want];
    for (k, room) in out.chunks_mut(block).enumerate() {
        let split = flags & 16 == 0 && wide <= 16 && block / wide >= 128;
        let whole = split && room.len() == block;
        let parts = if whole { wide } else { 1 };
        let part = room.len() / parts;
        let mut at = word(16 + 4 * k)?;
        let mut made = Vec::with_capacity(room.len());
        for _ in 0..parts {
            let long = word(at)?;
            let held = z.get(at + 4..at + 4 + long)?;
            if long == part {
                made.extend_from_slice(held);
            } else {
                made.extend(lz4_flex::block::decompress(held, part).ok()?);
            }
            at += 4 + long;
        }
        if made.len() != room.len() {
            return None;
        }
        let apart = if shuffled { room.len() / wide } else { 0 };
        for (i, slot) in room.iter_mut().enumerate() {
            *slot = match i / wide < apart {
                true => made[i / wide + (i % wide) * apart],
                false => made[i],
            };
        }
    }
    Some(out)
}
