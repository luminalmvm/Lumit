use std::rc::Rc;

use super::colour::Space;
use super::object::Obj;
use super::shading::Gradient;

pub(super) type Matrix = [f64; 6];
pub(super) const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

pub(super) fn then(a: &Matrix, b: &Matrix) -> Matrix {
    [
        a[0] * b[0] + a[1] * b[2],
        a[0] * b[1] + a[1] * b[3],
        a[2] * b[0] + a[3] * b[2],
        a[2] * b[1] + a[3] * b[3],
        a[4] * b[0] + a[5] * b[2] + b[4],
        a[4] * b[1] + a[5] * b[3] + b[5],
    ]
}

pub(super) fn apply(m: &Matrix, p: [f64; 2]) -> [f64; 2] {
    [
        p[0] * m[0] + p[1] * m[2] + m[4],
        p[0] * m[1] + p[1] * m[3] + m[5],
    ]
}

pub(super) fn turned(m: &Matrix, p: [f64; 2]) -> [f64; 2] {
    [p[0] * m[0] + p[1] * m[2], p[0] * m[1] + p[1] * m[3]]
}

pub(super) fn inverse(m: &Matrix) -> Option<Matrix> {
    let d = m[0] * m[3] - m[1] * m[2];
    if !d.is_finite() || d.abs() < 1e-18 {
        return None;
    }
    let [a, b, c, e] = [m[3] / d, -m[1] / d, -m[2] / d, m[0] / d];
    Some([a, b, c, e, -(m[4] * a + m[5] * c), -(m[4] * b + m[5] * e)])
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Seg {
    Move([f64; 2]),
    Line([f64; 2]),
    Curve([f64; 2], [f64; 2], [f64; 2]),
    Close,
}

pub(super) type Path = Rc<Vec<Seg>>;

pub(super) fn bounds(path: &[Seg]) -> Option<[f64; 4]> {
    let mut b: Option<[f64; 4]> = None;
    let mut add = |p: [f64; 2]| {
        b = Some(b.map_or([p[0], p[1], p[0], p[1]], |b| {
            [
                b[0].min(p[0]),
                b[1].min(p[1]),
                b[2].max(p[0]),
                b[3].max(p[1]),
            ]
        }));
    };
    for seg in path {
        match *seg {
            Seg::Move(p) | Seg::Line(p) => add(p),
            Seg::Curve(a, c, p) => [a, c, p].into_iter().for_each(&mut add),
            Seg::Close => {}
        }
    }
    b
}

pub(super) fn rectangle(b: [f64; 4]) -> Vec<Seg> {
    vec![
        Seg::Move([b[0], b[1]]),
        Seg::Line([b[2], b[1]]),
        Seg::Line([b[2], b[3]]),
        Seg::Line([b[0], b[3]]),
        Seg::Close,
    ]
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Paint {
    Flat([f64; 3]),
    Gradient(Rc<Gradient>),
    Unknown,
    Nothing,
}

#[derive(Clone)]
pub(super) struct State {
    pub ctm: Matrix,
    pub path: Path,
    pub at: Option<[f64; 2]>,
    pub from: [f64; 2],
    pub clip: usize,
    pub clips: Rc<Vec<usize>>,
    pub paint: Paint,
    pub space: Rc<Space>,
    pub space_obj: Option<Obj>,
    pub colour: Rc<Vec<f64>>,
    pub pattern: Option<Obj>,
    pub width: f64,
    pub cap: i64,
    pub join: i64,
    pub mitre: f64,
    pub dash: Rc<(Vec<f64>, f64)>,
    pub flat: f64,
    pub adjust: bool,
    pub overprint: bool,
    pub font: Option<u32>,
}

impl State {
    pub fn new() -> State {
        State {
            ctm: IDENTITY,
            path: Rc::default(),
            at: None,
            from: [0.0; 2],
            clip: 0,
            clips: Rc::default(),
            paint: Paint::Flat([0.0; 3]),
            space: Rc::new(Space::Grey),
            space_obj: None,
            colour: Rc::new(vec![0.0]),
            pattern: None,
            width: 1.0,
            cap: 0,
            join: 0,
            mitre: 10.0,
            dash: Rc::default(),
            flat: 1.0,
            adjust: false,
            overprint: false,
            font: None,
        }
    }
}

pub(super) struct Saved {
    pub state: State,
    pub save: Option<u32>,
}
