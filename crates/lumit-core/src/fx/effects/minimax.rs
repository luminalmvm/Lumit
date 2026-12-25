use crate::fx::{
    maths, params::Params, registry::EffectDef, registry::EffectMetadata, schema::EffectSchema,
};
use lumit_fx_macros::Effect;

pub const MAX_RADIUS: u32 = 500;

pub const OPERATION_OPTIONS: &[&str] = &[
    "Maximum",
    "Minimum",
    "Maximum then minimum",
    "Minimum then maximum",
];
pub const CHANNEL_OPTIONS: &[&str] = &[
    "Colour",
    "Alpha",
    "Colour and alpha",
    "Red",
    "Green",
    "Blue",
];
pub const SHAPE_OPTIONS: &[&str] = &["Round", "Square"];

#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "minimax",
    label = "Minimax",
    version = 1,
    category = Stylise,
    cost = Moderate,
    roi = PaddedPx(1000.0),
    premultiplied = false,
)]
pub struct Minimax {
    #[choice(label = "Operation", options = *OPERATION_OPTIONS, default = 0)]
    pub operation: u32,

    #[slider(
        min = 0.0,
        max = 100.0,
        default = 10.0,
        hard_min = 0.0,
        hard_max = 500.0,
        unit = Px
    )]
    pub radius: f32,

    #[slider(
        min = -180.0,
        max = 180.0,
        default = 90.0,
        hard_min = -3600.0,
        hard_max = 3600.0,
        unit = Degrees
    )]
    pub angle: f32,

    #[slider(
        min = 0.0,
        max = 100.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub directional: f32,

    #[choice(label = "Shape", options = *SHAPE_OPTIONS, default = 0)]
    pub shape: u32,

    #[choice(label = "Channels", options = *CHANNEL_OPTIONS, default = 0)]
    pub channels: u32,

    #[toggle(label = "Keep edges", default = true)]
    pub keep_edges: bool,

    #[slider(
        min = 0.0,
        max = 100.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub mix: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MinimaxParams {
    pub radius: u32,
    pub line: u32,
    pub dir: [f32; 2],
    pub first_max: bool,
    pub second_max: Option<bool>,
    pub picked: [bool; 4],
    pub round: bool,
    pub keep_edges: bool,
    pub mix: f32,
}

impl Minimax {
    #[must_use]
    pub fn either_side(self) -> ([MinimaxParams; 2], f32) {
        let (whole, part) = maths::whole_and_part(self.radius.clamp(0.0, MAX_RADIUS as f32));
        let at = |radius: f32| Self { radius, ..self }.packed();
        ([at(whole), at(whole + 1.0)], part)
    }

    #[must_use]
    pub fn packed(self) -> MinimaxParams {
        let (first_max, second_max) = match self.operation {
            1 => (false, None),
            2 => (true, Some(false)),
            3 => (false, Some(true)),
            _ => (true, None),
        };
        let picked = match self.channels {
            1 => [false, false, false, true],
            2 => [true; 4],
            3 => [true, false, false, false],
            4 => [false, true, false, false],
            5 => [false, false, true, false],
            _ => [true, true, true, false],
        };
        let total = ((self.radius.max(0.0) + 0.5).floor() as u32).min(MAX_RADIUS);
        let k = (self.directional / 100.0).clamp(0.0, 1.0);
        let line = ((total as f32 * k + 0.5).floor() as u32).min(total);
        let a = self.angle.to_radians();
        MinimaxParams {
            radius: total - line,
            line,
            dir: [a.cos(), a.sin()],
            first_max,
            second_max,
            picked,
            round: self.shape != 1,
            keep_edges: self.keep_edges,
            mix: (self.mix / 100.0).clamp(0.0, 1.0),
        }
    }
}

impl MinimaxParams {
    #[must_use]
    pub fn reach(&self) -> u32 {
        self.radius + self.line
    }

    #[must_use]
    pub fn along(&self) -> Vec<[i32; 2]> {
        (1..=self.line as i32)
            .map(|t| self.dir.map(|d| (t as f32 * d + 0.5).floor() as i32))
            .collect()
    }
}

#[must_use]
pub fn half_width(radius: u32, dy: u32) -> u32 {
    (radius * radius + radius).saturating_sub(dy * dy).isqrt()
}

fn pick(max: bool, a: f32, b: f32) -> f32 {
    if max {
        a.max(b)
    } else {
        a.min(b)
    }
}

fn run_line(line: &[[f32; 4]], r: usize, max: bool, keep_edges: bool, out: &mut [[f32; 4]]) {
    let (n, len) = (line.len(), 2 * r + 1);
    let past = |end: [f32; 4]| if keep_edges { end } else { [0.0; 4] };
    let mut padded = vec![past(line[0]); r];
    padded.extend_from_slice(line);
    padded.extend(std::iter::repeat_n(past(line[n - 1]), r));

    let join = |a: [f32; 4], b: [f32; 4]| std::array::from_fn(|c| pick(max, a[c], b[c]));
    let mut ahead = padded.clone();
    let mut behind = padded;
    for i in 1..ahead.len() {
        if i % len != 0 {
            ahead[i] = join(ahead[i - 1], ahead[i]);
        }
    }
    for i in (0..behind.len() - 1).rev() {
        if i % len != len - 1 {
            behind[i] = join(behind[i + 1], behind[i]);
        }
    }
    for (i, o) in out.iter_mut().enumerate() {
        *o = join(behind[i], ahead[i + len - 1]);
    }
}

fn line_pass(src: &[[f32; 4]], w: usize, h: usize, max: bool, p: &MinimaxParams) -> Vec<[f32; 4]> {
    let along = p.along();
    let mut out = src.to_vec();
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let o = &mut out[y as usize * w + x as usize];
            for [dx, dy] in &along {
                for (qx, qy) in [(x + dx, y + dy), (x - dx, y - dy)] {
                    let inside = qx >= 0 && qy >= 0 && qx < w as i32 && qy < h as i32;
                    if !inside && p.keep_edges {
                        continue;
                    }
                    let s = if inside {
                        src[qy as usize * w + qx as usize]
                    } else {
                        [0.0; 4]
                    };
                    *o = std::array::from_fn(|c| pick(max, o[c], s[c]));
                }
            }
        }
    }
    out
}

fn one_pass(src: &[[f32; 4]], w: usize, h: usize, max: bool, p: &MinimaxParams) -> Vec<[f32; 4]> {
    let shaped = if p.radius > 0 {
        shape_pass(src, w, h, max, p)
    } else {
        src.to_vec()
    };
    if p.line > 0 {
        line_pass(&shaped, w, h, max, p)
    } else {
        shaped
    }
}

fn shape_pass(src: &[[f32; 4]], w: usize, h: usize, max: bool, p: &MinimaxParams) -> Vec<[f32; 4]> {
    let r = p.radius as usize;
    let rows = |half: usize| {
        let mut out = vec![[0.0; 4]; w * h];
        for (line, to) in src.chunks_exact(w).zip(out.chunks_exact_mut(w)) {
            run_line(line, half, max, p.keep_edges, to);
        }
        out
    };
    if !p.round {
        let across = rows(r);
        let mut out = across.clone();
        let mut column = vec![[0.0; 4]; h];
        let mut done = vec![[0.0; 4]; h];
        for x in 0..w {
            for y in 0..h {
                column[y] = across[y * w + x];
            }
            run_line(&column, r, max, p.keep_edges, &mut done);
            for y in 0..h {
                out[y * w + x] = done[y];
            }
        }
        return out;
    }
    let mut out = src.to_vec();
    for dy in 0..=p.radius {
        let across = rows(half_width(p.radius, dy) as usize);
        for y in 0..h as isize {
            for row in [y - dy as isize, y + dy as isize] {
                let inside = row >= 0 && row < h as isize;
                if !inside && p.keep_edges {
                    continue;
                }
                for x in 0..w {
                    let s = if inside {
                        across[row as usize * w + x]
                    } else {
                        [0.0; 4]
                    };
                    let o = &mut out[y as usize * w + x];
                    *o = std::array::from_fn(|c| pick(max, o[c], s[c]));
                }
            }
        }
    }
    out
}

pub fn minimax(rgba: &mut [f32], w: u32, h: u32, p: &MinimaxParams) {
    if p.reach() == 0 || w == 0 || h == 0 {
        return;
    }
    let (w, h) = (w as usize, h as usize);
    let straight: Vec<[f32; 4]> = rgba
        .chunks_exact(4)
        .map(|c| {
            let k = if c[3] > 0.0 { 1.0 / c[3] } else { 0.0 };
            [c[0] * k, c[1] * k, c[2] * k, c[3]]
        })
        .collect();
    let mut found = one_pass(&straight, w, h, p.first_max, p);
    if let Some(max) = p.second_max {
        found = one_pass(&found, w, h, max, p);
    }
    for (o, (was, now)) in rgba.chunks_exact_mut(4).zip(straight.iter().zip(&found)) {
        let v: [f32; 4] = std::array::from_fn(|c| if p.picked[c] { now[c] } else { was[c] });
        for c in 0..4 {
            let new = if c < 3 { v[c] * v[3] } else { v[3] };
            o[c] = o[c] * (1.0 - p.mix) + new * p.mix;
        }
    }
}

pub struct MinimaxDef;

impl EffectDef for MinimaxDef {
    fn schema(&self) -> &'static EffectSchema {
        &<Minimax as EffectMetadata>::SCHEMA
    }

    fn apply_cpu(&self, rgba: &mut [f32], w: u32, h: u32, p: Params<'_>) {
        let ([below, above], part) = Minimax::read(p).either_side();
        if part <= 0.0 {
            return minimax(rgba, w, h, &below);
        }
        let mut far = rgba.to_vec();
        minimax(rgba, w, h, &below);
        minimax(&mut far, w, h, &above);
        for (near, far) in rgba.iter_mut().zip(far) {
            *near = *near * (1.0 - part) + far * part;
        }
    }

    fn spread_px(&self, p: Params<'_>) -> [f32; 2] {
        let ([below, above], part) = Minimax::read(p).either_side();
        let s = if part > 0.0 { above } else { below };
        let grows = s.first_max || s.second_max == Some(true);
        let reach = if grows && s.picked[3] && !s.keep_edges && s.mix > 0.0 {
            s.reach() as f32
        } else {
            0.0
        };
        [reach, reach]
    }
}
