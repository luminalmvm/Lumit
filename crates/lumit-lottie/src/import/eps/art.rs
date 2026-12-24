use std::fmt::Write;
use std::rc::Rc;

use super::shading::{Gradient, Shape};
use super::state::{bounds, Paint, Path, Seg};

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Stroke {
    pub paint: Paint,
    pub width: f64,
    pub cap: i64,
    pub join: i64,
    pub mitre: f64,
    pub dashes: Vec<f64>,
    pub offset: f64,
}

struct Mark {
    path: Path,
    fill: Option<(Paint, bool)>,
    stroke: Option<Stroke>,
    clips: Vec<usize>,
    layer: usize,
}

pub(super) struct Clip {
    pub parent: usize,
    pub path: Path,
    pub even_odd: bool,
    bounds: [f64; 4],
    square: bool,
}

#[derive(Default)]
pub(super) struct Art {
    marks: Vec<Mark>,
    clips: Vec<Clip>,
    layers: Vec<Option<String>>,
    layer: usize,
    pub cut: bool,
    pub page: Option<[f64; 4]>,
}

const NEAR: f64 = 1e-3;
const CLIPS: usize = 24;

fn square(path: &[Seg]) -> bool {
    let mut points = Vec::with_capacity(6);
    for (i, seg) in path.iter().enumerate() {
        match seg {
            Seg::Move(p) if i == 0 => points.push(*p),
            Seg::Line(p) if points.len() < 6 => points.push(*p),
            Seg::Move(_) if i + 1 == path.len() => {}
            Seg::Close => {}
            _ => return false,
        }
    }
    points.dedup_by(|a, b| (a[0] - b[0]).abs() < NEAR && (a[1] - b[1]).abs() < NEAR);
    let closes = matches!((points.first(), points.last()), (Some(a), Some(b))
        if (a[0] - b[0]).abs() < NEAR && (a[1] - b[1]).abs() < NEAR);
    if closes {
        points.pop();
    }
    let [a, b, c, d] = points.as_slice() else {
        return false;
    };
    let flat = |a: &[f64; 2], b: &[f64; 2], k: usize| (a[k] - b[k]).abs() < NEAR;
    (flat(a, b, 0) && flat(b, c, 1) && flat(c, d, 0) && flat(d, a, 1))
        || (flat(a, b, 1) && flat(b, c, 0) && flat(c, d, 1) && flat(d, a, 0))
}

fn holds(outer: [f64; 4], inner: [f64; 4]) -> bool {
    outer[0] <= inner[0] + NEAR
        && outer[1] <= inner[1] + NEAR
        && outer[2] >= inner[2] - NEAR
        && outer[3] >= inner[3] - NEAR
}

fn apart(a: [f64; 4], b: [f64; 4]) -> bool {
    a[2] < b[0] || b[2] < a[0] || a[3] < b[1] || b[3] < a[1]
}

impl Art {
    pub fn is_empty(&self) -> bool {
        self.marks.is_empty()
    }

    pub fn open_layer(&mut self, name: Option<String>) {
        self.layers.push(name);
        self.layer = self.layers.len();
    }

    pub fn close_layer(&mut self) {
        self.layer = 0;
    }

    pub fn clip(&self, id: usize) -> Option<&Clip> {
        self.clips.get(id.checked_sub(1)?)
    }

    pub fn add_clip(&mut self, parent: usize, path: Path, even_odd: bool) -> usize {
        let same = self
            .clip(parent)
            .is_some_and(|c| c.even_odd == even_odd && c.path == path);
        if same {
            return parent;
        }
        self.clips.push(Clip {
            parent,
            bounds: bounds(&path).unwrap_or([f64::MAX, f64::MAX, f64::MIN, f64::MIN]),
            square: square(&path),
            path,
            even_odd,
        });
        self.clips.len()
    }

    pub fn chain_len(&self, mut clip: usize) -> u64 {
        let mut n = 0;
        while let Some(c) = self.clip(clip) {
            n += 1;
            clip = c.parent;
        }
        n
    }

    fn chain(&mut self, mut clip: usize, inside: [f64; 4]) -> Option<Vec<usize>> {
        let mut out = Vec::new();
        while let Some(c) = self.clip(clip) {
            if apart(c.bounds, inside) {
                return None;
            }
            let page = self.page.is_some_and(|page| holds(c.bounds, page));
            if !(c.square && (page || holds(c.bounds, inside))) {
                out.push(clip);
            }
            clip = c.parent;
        }
        self.cut |= out.len() > CLIPS;
        out.truncate(CLIPS);
        out.reverse();
        Some(out)
    }

    pub fn fill(&mut self, path: Path, clip: usize, paint: Paint, even_odd: bool) {
        let Some(clips) = bounds(&path).and_then(|b| self.chain(clip, b)) else {
            return;
        };
        self.marks.push(Mark {
            path,
            fill: Some((paint, even_odd)),
            stroke: None,
            clips,
            layer: self.layer,
        });
    }

    pub fn stroke(&mut self, path: Path, clip: usize, stroke: Stroke) {
        let half = stroke.width * 0.5;
        let reach = if stroke.join == 0 && !square(&path) {
            half * stroke.mitre.max(1.5)
        } else {
            half * 1.5
        };
        let grown = |b: [f64; 4]| [b[0] - reach, b[1] - reach, b[2] + reach, b[3] + reach];
        let Some(clips) = bounds(&path).and_then(|b| self.chain(clip, grown(b))) else {
            return;
        };
        let layer = self.layer;
        if let Some(last) = self.marks.last_mut() {
            let same = Rc::ptr_eq(&last.path, &path) || last.path == path;
            if same && last.stroke.is_none() && last.layer == layer && last.clips == clips {
                last.stroke = Some(stroke);
                return;
            }
        }
        self.marks.push(Mark {
            path,
            fill: None,
            stroke: Some(stroke),
            clips,
            layer,
        });
    }

    pub fn bounds(&self) -> Option<[f64; 4]> {
        let mut all: Option<[f64; 4]> = None;
        for mark in &self.marks {
            if let Some(b) = bounds(&mark.path) {
                all = Some(all.map_or(b, |a| {
                    [
                        a[0].min(b[0]),
                        a[1].min(b[1]),
                        a[2].max(b[2]),
                        a[3].max(b[3]),
                    ]
                }));
            }
        }
        all
    }

    pub fn svg(&self, page: [f64; 4], name: &str) -> String {
        let page = Page(page);
        let size = [page.0[2] - page.0[0], page.0[3] - page.0[1]];
        let (mut defs, mut body) = (String::new(), String::new());
        let mut used = vec![false; self.clips.len() + 1];
        let mut gradients: Vec<Rc<Gradient>> = Vec::new();
        let mut open: Vec<usize> = Vec::new();
        let mut layer = None;
        for mark in &self.marks {
            if layer != Some(mark.layer) {
                close(&mut body, &mut open, 0);
                if layer.is_some() {
                    body.push_str("</g>\n");
                }
                let named = mark.layer.checked_sub(1).and_then(|n| self.layers.get(n));
                let label = match named {
                    Some(Some(own)) => own.clone(),
                    Some(None) => format!("Layer {}", mark.layer),
                    None => name.to_owned(),
                };
                let _ = write!(body, "<g id=\"part{}", mark.layer);
                let _ = writeln!(body, "\" data-name=\"{}\">", escaped(&label));
                layer = Some(mark.layer);
            }
            let shared = open.iter().zip(&mark.clips).take_while(|(a, b)| a == b);
            let shared = shared.count();
            close(&mut body, &mut open, shared);
            for clip in mark.clips.iter().skip(shared) {
                if let (Some(seen), Some(c)) = (used.get_mut(*clip), self.clip(*clip)) {
                    if !std::mem::replace(seen, true) {
                        let _ = write!(defs, "<clipPath id=\"clip{clip}\"><path");
                        if c.even_odd {
                            defs.push_str(" clip-rule=\"evenodd\"");
                        }
                        page.path(&mut defs, &c.path);
                        defs.push_str("/></clipPath>\n");
                    }
                }
                let _ = writeln!(body, "<g clip-path=\"url(#clip{clip})\">");
                open.push(*clip);
            }
            body.push_str("<path");
            match &mark.fill {
                Some((paint, even_odd)) => {
                    page.paint(&mut body, "fill", paint, &mut gradients);
                    if *even_odd {
                        body.push_str(" fill-rule=\"evenodd\"");
                    }
                }
                None => body.push_str(" fill=\"none\""),
            }
            if let Some(s) = &mark.stroke {
                page.stroke(&mut body, s, &mut gradients);
            }
            page.path(&mut body, &mark.path);
            body.push_str("/>\n");
        }
        close(&mut body, &mut open, 0);
        if layer.is_some() {
            body.push_str("</g>\n");
        }
        for (n, gradient) in gradients.iter().enumerate() {
            page.gradient(&mut defs, n, gradient);
        }
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" \
             viewBox=\"0 0 {w} {h}\">\n<defs>\n{defs}</defs>\n{body}</svg>\n",
            w = size[0],
            h = size[1],
        )
    }
}

fn close(body: &mut String, open: &mut Vec<usize>, keep: usize) {
    while open.len() > keep {
        open.pop();
        body.push_str("</g>\n");
    }
}

fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().filter(|c| !c.is_control()) {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\u{fffe}' | '\u{ffff}' => {}
            _ => out.push(c),
        }
    }
    out
}

fn tidy(n: f64) -> f64 {
    let n = if n.is_finite() { n } else { 0.0 };
    (n.clamp(-1e7, 1e7) * 1e4).round() / 1e4 + 0.0
}

struct Page([f64; 4]);

impl Page {
    fn at(&self, p: [f64; 2]) -> [f64; 2] {
        [tidy(p[0] - self.0[0]), tidy(self.0[3] - p[1])]
    }

    fn path(&self, out: &mut String, path: &[Seg]) {
        out.push_str(" d=\"");
        for seg in path {
            let _ = match *seg {
                Seg::Move(p) => {
                    let [x, y] = self.at(p);
                    write!(out, "M{x} {y}")
                }
                Seg::Line(p) => {
                    let [x, y] = self.at(p);
                    write!(out, "L{x} {y}")
                }
                Seg::Curve(a, b, p) => {
                    let ([a, b], [c, d], [x, y]) = (self.at(a), self.at(b), self.at(p));
                    write!(out, "C{a} {b} {c} {d} {x} {y}")
                }
                Seg::Close => write!(out, "Z"),
            };
        }
        out.push('"');
    }

    fn paint(&self, out: &mut String, what: &str, paint: &Paint, held: &mut Vec<Rc<Gradient>>) {
        let _ = match paint {
            Paint::Flat(c) => write!(out, " {what}=\"{}\"", colour(*c)),
            Paint::Gradient(g) => {
                let near = held.len().saturating_sub(64);
                let known = held.iter().skip(near).position(|h| h == g);
                let n = known.map(|n| n + near).unwrap_or_else(|| {
                    held.push(Rc::clone(g));
                    held.len() - 1
                });
                write!(out, " {what}=\"url(#ramp{n})\"")
            }
            Paint::Unknown | Paint::Nothing => write!(out, " {what}=\"none\""),
        };
    }

    fn stroke(&self, out: &mut String, s: &Stroke, held: &mut Vec<Rc<Gradient>>) {
        self.paint(out, "stroke", &s.paint, held);
        let cap = ["butt", "round", "square"];
        let join = ["miter", "round", "bevel"];
        let pick = |of: [&'static str; 3], n: i64| {
            usize::try_from(n)
                .ok()
                .and_then(|n| of.get(n).copied())
                .unwrap_or(of[0])
        };
        let _ = write!(
            out,
            " stroke-width=\"{}\" stroke-linecap=\"{}\" stroke-linejoin=\"{}\" \
             stroke-miterlimit=\"{}\"",
            tidy(s.width).max(1e-4),
            pick(cap, s.cap),
            pick(join, s.join),
            tidy(s.mitre).max(1.0),
        );
        if !s.dashes.is_empty() {
            out.push_str(" stroke-dasharray=\"");
            for (n, d) in s.dashes.iter().enumerate() {
                let _ = write!(out, "{}{}", if n > 0 { " " } else { "" }, tidy(*d));
            }
            let _ = write!(out, "\" stroke-dashoffset=\"{}\"", tidy(s.offset));
        }
    }

    fn gradient(&self, out: &mut String, n: usize, g: &Gradient) {
        let m = g.matrix;
        let flipped = [m[0], -m[1], m[2], -m[3], m[4] - self.0[0], self.0[3] - m[5]];
        let tag = match g.shape {
            Shape::Line([x1, y1, x2, y2]) => {
                let _ = write!(
                    out,
                    "<linearGradient id=\"ramp{n}\" x1=\"{x1}\" y1=\"{y1}\" x2=\"{x2}\" y2=\"{y2}\""
                );
                "linearGradient"
            }
            Shape::Circle {
                at,
                r,
                focus,
                inner,
            } => {
                let _ = write!(
                    out,
                    "<radialGradient id=\"ramp{n}\" cx=\"{}\" cy=\"{}\" r=\"{r}\" fx=\"{}\" fy=\"{}\" fr=\"{inner}\"",
                    at[0], at[1], focus[0], focus[1]
                );
                "radialGradient"
            }
        };
        let [a, b, c, d, e, f] = flipped;
        let _ = writeln!(
            out,
            " gradientUnits=\"userSpaceOnUse\" gradientTransform=\"matrix({a} {b} {c} {d} {e} {f})\">"
        );
        for (at, c) in &g.stops {
            let _ = writeln!(
                out,
                "<stop offset=\"{}\" stop-color=\"{}\"/>",
                (at * 1e5).round() / 1e5,
                colour(*c)
            );
        }
        let _ = writeln!(out, "</{tag}>");
    }
}

fn colour(c: [f64; 3]) -> String {
    let [r, g, b] = c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
    format!("#{r:02x}{g:02x}{b:02x}")
}
