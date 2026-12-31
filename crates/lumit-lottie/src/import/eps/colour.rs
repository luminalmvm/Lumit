use std::rc::Rc;

use super::object::{Kind, Obj};
use super::state::Paint;
use super::vm::{Halt, Step, Vm};

const NESTED: u32 = 8;

#[derive(Clone, Debug)]
pub(super) enum Space {
    Grey,
    Rgb,
    Cmyk,
    Lab {
        white: [f64; 3],
        range: [f64; 4],
    },
    Indexed {
        base: Rc<Space>,
        table: Obj,
    },
    Tint {
        count: usize,
        other: Rc<Space>,
        tint: Obj,
        nothing: bool,
    },
    Pattern,
}

impl Space {
    pub fn count(&self) -> usize {
        match self {
            Space::Grey | Space::Indexed { .. } => 1,
            Space::Rgb | Space::Lab { .. } => 3,
            Space::Cmyk => 4,
            Space::Tint { count, .. } => *count,
            Space::Pattern => 0,
        }
    }

    pub fn first(&self) -> Vec<f64> {
        match self {
            Space::Cmyk => vec![0.0, 0.0, 0.0, 1.0],
            Space::Tint { count, .. } => vec![1.0; *count],
            other => vec![0.0; other.count()],
        }
    }
}

pub(super) fn cmyk(c: [f64; 4]) -> [f64; 3] {
    let [c, m, y, k] = c.map(|v| v.clamp(0.0, 1.0));
    [c, m, y].map(|v| (1.0 - v) * (1.0 - k))
}

pub(super) fn hsb(h: f64, s: f64, b: f64) -> [f64; 3] {
    let [h, s, b] = [h, s, b].map(|v| v.clamp(0.0, 1.0));
    let h = h * 6.0;
    let f = h.fract();
    let (p, q, t) = (b * (1.0 - s), b * (1.0 - s * f), b * (1.0 - s * (1.0 - f)));
    match h as u32 % 6 {
        0 => [b, t, p],
        1 => [q, b, p],
        2 => [p, b, t],
        3 => [p, q, b],
        4 => [t, p, b],
        _ => [b, p, q],
    }
}

fn lab(c: [f64; 3], white: [f64; 3], range: [f64; 4]) -> [f64; 3] {
    let m = (c[0].clamp(0.0, 100.0) + 16.0) / 116.0;
    let l = m + c[1].clamp(range[0], range[1]) / 500.0;
    let n = m - c[2].clamp(range[2], range[3]) / 200.0;
    let g = |x: f64| {
        if x >= 6.0 / 29.0 {
            x * x * x
        } else {
            108.0 / 841.0 * (x - 4.0 / 29.0)
        }
    };
    let d65 = [0.9505, 1.0, 1.089];
    let at = |x: f64, k: usize| g(x) * if white[k] > 0.0 { d65[k] } else { 0.0 };
    let (x, y, z) = (at(l, 0), at(m, 1), at(n, 2));
    [
        3.2406 * x - 1.5372 * y - 0.4986 * z,
        -0.9689 * x + 1.8758 * y + 0.0415 * z,
        0.0557 * x - 0.2040 * y + 1.0570 * z,
    ]
    .map(|v| {
        if v <= 0.003_130_8 {
            12.92 * v
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        }
    })
}

fn three(c: &[f64]) -> [f64; 3] {
    std::array::from_fn(|i| c.get(i).copied().unwrap_or(0.0))
}

const MOST_INKS: u32 = 256;

impl Vm<'_> {
    pub(super) fn space(&mut self, obj: Obj, depth: u32) -> Result<Space, Halt> {
        if depth > NESTED {
            return Err(Halt::Err("limitcheck"));
        }
        let (name, items) = match obj.kind {
            Kind::Name(n) => (n, Vec::new()),
            Kind::Array(s) => {
                self.step(u64::from(s.len) / 8)?;
                let items = self
                    .arena
                    .items(s)
                    .iter()
                    .take(4)
                    .copied()
                    .collect::<Vec<_>>();
                match items.first().map(|o| o.kind) {
                    Some(Kind::Name(n)) => (n, items),
                    _ => return Err(Halt::Err("typecheck")),
                }
            }
            _ => return Err(Halt::Err("typecheck")),
        };
        let part = |n: usize| items.get(n).copied().ok_or(Halt::Err("rangecheck"));
        let text = self.arena.text(name).to_vec();
        self.step(text.len() as u64 / 16)?;
        Ok(match text.as_slice() {
            b"DeviceGray" => Space::Grey,
            b"DeviceRGB" => Space::Rgb,
            b"DeviceCMYK" => Space::Cmyk,
            b"CIEBasedA" => {
                self.tell_approximated("Colour space");
                Space::Grey
            }
            b"CIEBasedABC" => {
                let Kind::Dict(d) = part(1)?.kind else {
                    return Err(Halt::Err("typecheck"));
                };
                match self.lab_of(d) {
                    Some(space) => space,
                    None => {
                        self.tell_approximated("Colour space");
                        Space::Rgb
                    }
                }
            }
            b"CIEBasedDEF" => {
                self.tell_approximated("Colour space");
                Space::Rgb
            }
            b"CIEBasedDEFG" => {
                self.tell_approximated("Colour space");
                Space::Cmyk
            }
            b"Indexed" => {
                let base = Rc::new(self.space(part(1)?, depth + 1)?);
                Space::Indexed {
                    base,
                    table: part(3)?,
                }
            }
            b"Separation" | b"DeviceN" => {
                let (count, nothing) = match part(1)?.kind {
                    Kind::Array(names) if names.len > MOST_INKS => {
                        return Err(Halt::Err("limitcheck"))
                    }
                    Kind::Array(names) => (names.len as usize, false),
                    Kind::Name(n) => (1, self.arena.text(n) == b"None"),
                    Kind::Str(s) => (1, self.arena.bytes(s) == b"None"),
                    _ => return Err(Halt::Err("typecheck")),
                };
                self.step(count as u64 / 8)?;
                Space::Tint {
                    count,
                    nothing,
                    other: Rc::new(self.space(part(2)?, depth + 1)?),
                    tint: part(3)?,
                }
            }
            b"Pattern" => Space::Pattern,
            _ => return Err(Halt::Err("undefined")),
        })
    }

    fn lab_of(&mut self, dict: u32) -> Option<Space> {
        let numbers = |vm: &mut Self, name: &str| match vm.get(dict, name)?.kind {
            Kind::Array(s) => vm.list(s).ok(),
            _ => None,
        };
        let abc = numbers(self, "RangeABC")?;
        let white = three(&numbers(self, "WhitePoint")?);
        let [low, high, a0, a1, b0, b1] = abc.as_slice() else {
            return None;
        };
        (*low == 0.0 && *high == 100.0).then_some(Space::Lab {
            white,
            range: [*a0, *a1, *b0, *b1],
        })
    }

    pub(super) fn rgb(&mut self, space: &Space, c: &[f64]) -> Result<[f64; 3], Halt> {
        self.step(1)?;
        Ok(match space {
            Space::Grey => [c.first().copied().unwrap_or(0.0); 3],
            Space::Rgb => three(c),
            Space::Cmyk => cmyk(std::array::from_fn(|i| c.get(i).copied().unwrap_or(0.0))),
            Space::Lab { white, range } => lab(three(c), *white, *range),
            Space::Indexed { base, table } => {
                let n = c.first().copied().unwrap_or(0.0).max(0.0) as usize;
                let width = base.count();
                let comps: Vec<f64> = match table.kind {
                    Kind::Str(s) => self
                        .arena
                        .bytes(s)
                        .get(n.saturating_mul(width)..)
                        .unwrap_or_default()
                        .iter()
                        .take(width)
                        .map(|b| f64::from(*b) / 255.0)
                        .collect(),
                    _ => self.evaluate(*table, &[n as f64], width, 0)?,
                };
                self.deeper(|vm| vm.rgb(base, &comps))?
            }
            Space::Tint { other, tint, .. } => {
                let comps = self.evaluate(*tint, c, other.count(), 0)?;
                self.deeper(|vm| vm.rgb(other, &comps))?
            }
            Space::Pattern => [0.0; 3],
        })
    }

    pub(super) fn set_space(&mut self, space: Space, obj: Option<Obj>) -> Step {
        let first = space.first();
        self.gs.space = Rc::new(space);
        self.gs.space_obj = obj;
        self.gs.pattern = None;
        self.set_colour(first)
    }

    pub(super) fn set_colour(&mut self, c: Vec<f64>) -> Step {
        self.take(std::mem::size_of_val(c.as_slice()))?;
        let space = Rc::clone(&self.gs.space);
        self.gs.paint = match &*space {
            Space::Pattern => Paint::Unknown,
            Space::Tint { nothing: true, .. } => Paint::Nothing,
            Space::Tint { .. } | Space::Indexed { .. } => {
                Paint::Flat(self.deeper(|vm| vm.rgb(&space, &c))?)
            }
            space => Paint::Flat(self.rgb(space, &c)?),
        };
        self.gs.colour = Rc::new(c);
        Ok(())
    }
}
