use std::rc::Rc;

use super::object::{Kind, Obj, Span};
use super::state::{Matrix, Paint};
use super::vm::{Halt, Vm};

const SAMPLES: usize = 64;
const NESTED: u32 = 8;
const BOUNDS: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Shape {
    Line([f64; 4]),
    Circle {
        at: [f64; 2],
        r: f64,
        focus: [f64; 2],
        inner: f64,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Gradient {
    pub shape: Shape,
    pub stops: Vec<(f64, [f64; 3])>,
    pub matrix: Matrix,
}

#[derive(Clone, Copy)]
pub(super) struct Pattern {
    pub dict: u32,
    pub matrix: Matrix,
}

fn simplest(all: &[(f64, [f64; 3])], most: usize) -> Vec<(f64, [f64; 3])> {
    let mut slack = 0.6 / 255.0;
    loop {
        let mut keep = vec![false; all.len()];
        let mut spans = vec![(0usize, all.len().saturating_sub(1))];
        while let Some((from, to)) = spans.pop() {
            let (Some(a), Some(b)) = (all.get(from), all.get(to)) else {
                break;
            };
            for end in [from, to] {
                if let Some(k) = keep.get_mut(end) {
                    *k = true;
                }
            }
            let mut worst = (slack, None);
            for (i, p) in all.iter().enumerate().take(to).skip(from + 1) {
                let k = (p.0 - a.0) / (b.0 - a.0).max(1e-12);
                let off = (0..3)
                    .map(|c| (a.1[c] + (b.1[c] - a.1[c]) * k - p.1[c]).abs())
                    .fold(0.0, f64::max);
                if off > worst.0 {
                    worst = (off, Some(i));
                }
            }
            if let Some(i) = worst.1 {
                spans.push((from, i));
                spans.push((i, to));
            }
        }
        let kept: Vec<_> = all
            .iter()
            .zip(&keep)
            .filter(|(_, k)| **k)
            .map(|(p, _)| *p)
            .collect();
        if kept.len() <= most || slack > 1.0 {
            return kept;
        }
        slack *= 1.5;
    }
}

const LONGEST_LIST: u32 = 65_535;

impl Vm<'_> {
    fn floats(&mut self, dict: u32, name: &str) -> Option<Vec<f64>> {
        match self.get(dict, name)?.kind {
            Kind::Array(s) if s.len <= LONGEST_LIST => self.list(s).ok(),
            _ => None,
        }
    }

    fn whole(&mut self, dict: u32, name: &str) -> Option<i64> {
        self.get(dict, name)?.number().map(|n| n as i64)
    }

    pub(super) fn pattern_paint(&mut self, pattern: Pattern) -> Result<Paint, Halt> {
        if self.whole(pattern.dict, "PatternType") != Some(2) {
            return Ok(Paint::Unknown);
        }
        let Some(Kind::Dict(shading)) = self.get(pattern.dict, "Shading").map(|o| o.kind) else {
            return Ok(Paint::Unknown);
        };
        Ok(match self.gradient(shading, pattern.matrix)? {
            Some(g) => Paint::Gradient(Rc::new(g)),
            None => Paint::Unknown,
        })
    }

    pub(super) fn gradient(&mut self, dict: u32, matrix: Matrix) -> Result<Option<Gradient>, Halt> {
        let kind = self.whole(dict, "ShadingType").unwrap_or(0);
        if !matches!(kind, 2 | 3) {
            return Ok(None);
        }
        let (Some(coords), Some(space), Some(function)) = (
            self.floats(dict, "Coords"),
            self.get(dict, "ColorSpace"),
            self.get(dict, "Function"),
        ) else {
            return Err(Halt::Err("undefined"));
        };
        let space = self.space(space, 0)?;
        let domain = self
            .floats(dict, "Domain")
            .unwrap_or_else(|| vec![0.0, 1.0]);
        let (t0, t1) = match domain.as_slice() {
            [a, b, ..] => (*a, *b),
            _ => (0.0, 1.0),
        };
        let mut at: Vec<f64> = (0..=SAMPLES).map(|i| i as f64 / SAMPLES as f64).collect();
        if let Kind::Dict(f) = function.kind {
            let bounds = self.floats(f, "Bounds").unwrap_or_default();
            if bounds.len() > BOUNDS {
                self.tell_approximated("Gradient stops");
            }
            for b in bounds.into_iter().take(BOUNDS) {
                let k = (b - t0) / (t1 - t0);
                if k > 0.0 && k < 1.0 {
                    at.extend([k - 1e-5, k]);
                }
            }
        }
        at.sort_by(f64::total_cmp);
        let mut all = Vec::with_capacity(at.len());
        for k in at {
            let c = self.evaluate(function, &[t0 + (t1 - t0) * k], space.count(), 0)?;
            all.push((k, self.rgb(&space, &c)?.map(|v| v.clamp(0.0, 1.0))));
        }
        let extended = match self.get(dict, "Extend").map(|o| o.kind) {
            Some(Kind::Array(s)) => {
                let ends = self.arena.items(s);
                ends.len() == 2 && ends.iter().all(|e| e.kind == Kind::Bool(true))
            }
            _ => false,
        };
        if !extended {
            self.tell_approximated("Gradient spread");
        }
        let shape = match (kind, coords.as_slice()) {
            (2, [x0, y0, x1, y1]) => Shape::Line([*x0, *y0, *x1, *y1]),
            (3, [x0, y0, r0, x1, y1, r1]) => {
                let (mut inner, mut outer) = ([*x0, *y0, *r0], [*x1, *y1, *r1]);
                if r0 > r1 {
                    std::mem::swap(&mut inner, &mut outer);
                    all.reverse();
                    all.iter_mut().for_each(|s| s.0 = 1.0 - s.0);
                }
                let off = (inner[0] - outer[0]).hypot(inner[1] - outer[1]);
                if off + inner[2] > outer[2] {
                    self.tell_approximated("Radial gradient");
                }
                Shape::Circle {
                    at: [outer[0], outer[1]],
                    r: outer[2].max(0.0),
                    focus: [inner[0], inner[1]],
                    inner: inner[2].max(0.0),
                }
            }
            _ => return Err(Halt::Err("rangecheck")),
        };
        self.step(all.len().pow(2) as u64 / 16)?;
        let stops = simplest(&all, lumit_core::shape::MAX_GRADIENT_STOPS + 2);
        Ok(Some(Gradient {
            shape,
            stops,
            matrix,
        }))
    }

    pub(super) fn evaluate(
        &mut self,
        function: Obj,
        input: &[f64],
        want: usize,
        depth: u32,
    ) -> Result<Vec<f64>, Halt> {
        if depth > NESTED {
            return Err(Halt::Err("limitcheck"));
        }
        self.step(4 + input.len() as u64 / 8)?;
        self.deeper(|vm| vm.answer(function, input, want, depth))
    }

    fn answer(
        &mut self,
        function: Obj,
        input: &[f64],
        want: usize,
        depth: u32,
    ) -> Result<Vec<f64>, Halt> {
        match function.kind {
            Kind::Dict(d) => self.function(d, input, want, depth),
            Kind::Array(s) if !function.exec => {
                self.step(u64::from(s.len) / 8)?;
                let mut out = Vec::new();
                for i in 0..s.len as usize {
                    let Some(f) = self.arena.items(s).get(i).copied() else {
                        break;
                    };
                    out.extend(self.evaluate(f, input, 1, depth + 1)?.first());
                }
                Ok(out)
            }
            _ => {
                let base = self.stack.len();
                for n in input {
                    self.push_real(*n)?;
                }
                self.exec(function)?;
                if self.stack.len() < base {
                    return Err(Halt::Err("stackunderflow"));
                }
                let made = self.stack.split_off(base);
                made.iter()
                    .rev()
                    .take(want)
                    .rev()
                    .map(|o| o.number().ok_or(Halt::Err("typecheck")))
                    .collect()
            }
        }
    }

    fn function(
        &mut self,
        d: u32,
        input: &[f64],
        want: usize,
        depth: u32,
    ) -> Result<Vec<f64>, Halt> {
        let domain = self.floats(d, "Domain").unwrap_or_default();
        let input: Vec<f64> = input
            .iter()
            .enumerate()
            .map(|(i, x)| match (domain.get(2 * i), domain.get(2 * i + 1)) {
                (Some(low), Some(high)) => x.min(*high).max(*low),
                _ => *x,
            })
            .collect();
        let x = input.first().copied().unwrap_or(0.0);
        let range = self.floats(d, "Range").unwrap_or_default();
        let mut out = match self.whole(d, "FunctionType") {
            Some(0) => self.sampled(d, &input, &domain, &range)?,
            Some(2) => {
                let c0 = self.floats(d, "C0").unwrap_or_else(|| vec![0.0]);
                let c1 = self.floats(d, "C1").unwrap_or_else(|| vec![1.0]);
                let n = self.get(d, "N").and_then(Obj::number).unwrap_or(1.0);
                let k = if n == 1.0 { x } else { x.max(0.0).powf(n) };
                c0.iter().zip(&c1).map(|(a, b)| a + k * (b - a)).collect()
            }
            Some(3) => {
                let functions: Option<Span> = match self.get(d, "Functions").map(|o| o.kind) {
                    Some(Kind::Array(s)) => Some(s),
                    _ => None,
                };
                let bounds = self.floats(d, "Bounds").unwrap_or_default();
                let encode = self.floats(d, "Encode").unwrap_or_default();
                let n = bounds.iter().take_while(|b| x >= **b).count();
                let pick = functions.and_then(|s| self.arena.items(s).get(n).copied());
                let pick = pick.ok_or(Halt::Err("rangecheck"))?;
                let low = n
                    .checked_sub(1)
                    .and_then(|i| bounds.get(i))
                    .or(domain.first());
                let high = bounds.get(n).or(domain.get(1));
                let (low, high) = (*low.unwrap_or(&0.0), *high.unwrap_or(&1.0));
                let e0 = encode.get(2 * n).copied().unwrap_or(0.0);
                let e1 = encode.get(2 * n + 1).copied().unwrap_or(1.0);
                let k = if high > low {
                    (x - low) / (high - low)
                } else {
                    0.0
                };
                self.evaluate(pick, &[e0 + (e1 - e0) * k], want, depth + 1)?
            }
            Some(4) => {
                let run = self.get(d, "Function").ok_or(Halt::Err("undefined"))?;
                self.evaluate(run, &input, want, depth + 1)?
            }
            _ => return Err(Halt::Err("rangecheck")),
        };
        for (i, v) in out.iter_mut().enumerate() {
            if let (Some(low), Some(high)) = (range.get(2 * i), range.get(2 * i + 1)) {
                *v = v.min(*high).max(*low);
            }
        }
        Ok(out)
    }

    fn sampled(
        &mut self,
        d: u32,
        input: &[f64],
        domain: &[f64],
        range: &[f64],
    ) -> Result<Vec<f64>, Halt> {
        let bad = || Halt::Err("rangecheck");
        let size: Vec<usize> = match self.get(d, "Size") {
            Some(Obj {
                kind: Kind::Array(s),
                ..
            }) => self.list(s)?.iter().map(|n| n.max(1.0) as usize).collect(),
            Some(o) => vec![o.number().ok_or_else(bad)?.max(1.0) as usize],
            None => return Err(bad()),
        };
        let bits = self.whole(d, "BitsPerSample").unwrap_or(8);
        let bits = usize::try_from(bits).ok().filter(|b| (1..=32).contains(b));
        let bits = bits.ok_or_else(bad)?;
        let encode = self.floats(d, "Encode").unwrap_or_default();
        let decode = self.floats(d, "Decode");
        let decode = decode.unwrap_or_else(|| range.to_vec());
        let source = self.get(d, "DataSource").ok_or_else(bad)?;
        let span = match source.kind {
            Kind::Str(s) => s,
            Kind::File(f) => {
                let bytes = self.read(f, super::vm::LIMITS.bytes as usize)?;
                let made = self.new_string(bytes)?;
                self.put_named(d, "DataSource", made)?;
                match made {
                    Kind::Str(s) => s,
                    _ => return Err(bad()),
                }
            }
            _ => return Err(bad()),
        };
        let outs = range.len() / 2;
        self.step(outs as u64 * 4)?;
        let data = self.arena.bytes(span);
        let full = 2f64.powi(bits as i32) - 1.0;
        let sample = |index: usize| -> f64 {
            let from = index.saturating_mul(bits);
            let mut v = 0u64;
            for bit in from..from.saturating_add(bits) {
                let byte = data.get(bit / 8).copied().unwrap_or(0);
                v = v << 1 | u64::from(byte >> (7 - bit % 8) & 1);
            }
            v as f64 / full
        };
        let placed: Vec<f64> = input
            .iter()
            .enumerate()
            .map(|(i, x)| {
                let most = size.get(i).map_or(0.0, |n| (*n - 1) as f64);
                let low = domain.get(2 * i).copied().unwrap_or(0.0);
                let high = domain.get(2 * i + 1).copied().unwrap_or(1.0);
                let e0 = encode.get(2 * i).copied().unwrap_or(0.0);
                let e1 = encode.get(2 * i + 1).copied().unwrap_or(most);
                (e0 + (x - low) / (high - low).max(1e-12) * (e1 - e0)).clamp(0.0, most)
            })
            .collect();
        let index = |pick: &dyn Fn(f64) -> f64| {
            let (mut at, mut stride) = (0usize, 1usize);
            for (e, n) in placed.iter().zip(&size) {
                at = at.saturating_add((pick(*e) as usize).saturating_mul(stride));
                stride = stride.saturating_mul(*n);
            }
            at
        };
        let (from, to, k) = if placed.len() == 1 {
            let e = placed.first().copied().unwrap_or(0.0);
            (index(&f64::floor), index(&f64::ceil), e.fract())
        } else {
            let near = index(&f64::round);
            (near, near, 0.0)
        };
        Ok((0..outs)
            .map(|j| {
                let a = sample(from.saturating_mul(outs).saturating_add(j));
                let b = sample(to.saturating_mul(outs).saturating_add(j));
                let v = a + (b - a) * k;
                let d0 = decode.get(2 * j).copied().unwrap_or(0.0);
                let d1 = decode.get(2 * j + 1).copied().unwrap_or(1.0);
                d0 + v * (d1 - d0)
            })
            .collect())
    }
}
