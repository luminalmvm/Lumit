use std::f64::consts::FRAC_PI_2;
use std::sync::Arc;

use uuid::Uuid;

use super::{bed, live, HORIZONTAL, MOTION_PATH};
use crate::anim::{Animation, Keyframe, Property, SideInterp, EASY_EASE};
use crate::edits::transform_ops;
use crate::fx::effects::particulate;
use crate::model::{
    comp_context, context_reader, parent_space, Composition, Document, EffectInstance, EffectValue,
    Layer, TransformGroup, TransformProp,
};
use crate::motion_path::{MotionPath, Trail};
use crate::ops::Op;
use crate::time::Rational;

const FRAME: [f64; 2] = [1920.0, 1080.0];
const FINER: i64 = 240_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewPath {
    Wave,
    FlyThrough,
    Coil,
    Loop,
    LoopTheLoop,
}

type Spots = Vec<([f64; 3], f64)>;

fn upright(points: &[[f64; 3]]) -> Spots {
    points.iter().map(|p| (*p, 0.0)).collect()
}

impl NewPath {
    pub const ALL: [Self; 5] = [
        Self::Wave,
        Self::FlyThrough,
        Self::Coil,
        Self::Loop,
        Self::LoopTheLoop,
    ];

    #[must_use]
    pub fn width(self) -> f64 {
        match self {
            Self::Wave | Self::FlyThrough => 330.0,
            Self::Coil => 185.0,
            Self::Loop => 360.0,
            Self::LoopTheLoop => 270.0,
        }
    }

    fn spots(self) -> Spots {
        match self {
            Self::Wave => upright(&[
                [-1330.0, 70.0, 60.0],
                [-880.0, 30.0, -230.0],
                [-440.0, -10.0, 190.0],
                [0.0, -30.0, -250.0],
                [450.0, -10.0, 200.0],
                [890.0, 40.0, -230.0],
                [1330.0, 20.0, 70.0],
            ]),
            Self::FlyThrough => vec![
                ([-2700.0, -1150.0, 5200.0], 0.0),
                ([-600.0, -760.0, 4100.0], 10.0),
                ([1050.0, -260.0, 2700.0], 26.0),
                ([640.0, 260.0, 1250.0], 8.0),
                ([-420.0, 210.0, 520.0], -16.0),
                ([-640.0, -90.0, -160.0], -22.0),
                ([-90.0, -150.0, -760.0], -6.0),
                ([520.0, 40.0, -1330.0], 10.0),
                ([1500.0, 330.0, -2300.0], 10.0),
            ],
            Self::Coil => {
                let mut points = vec![[-1500.0, -420.0, 260.0], [-560.0, -370.0, 330.0]];
                points.extend((0..9).map(|i| {
                    let (down, across) = (2.1 - f64::from(i) * FRAC_PI_2).sin_cos();
                    [445.0 * across, -300.0 + f64::from(i) * 75.0, 445.0 * down]
                }));
                points.extend([[620.0, 370.0, 250.0], [1500.0, 400.0, 120.0]]);
                upright(&points)
            }
            Self::Loop => {
                let round = |i: i32| {
                    let a = 0.4 + f64::from(i % 4) * FRAC_PI_2;
                    [640.0 * a.cos(), -90.0 * (a + 0.5).sin(), 640.0 * a.sin()]
                };
                upright(&std::array::from_fn::<_, 5, _>(|i| round(i as i32)))
            }
            Self::LoopTheLoop => [
                [-1700.0, 400.0, 420.0],
                [-760.0, 400.0, 250.0],
                [40.0, 395.0, 110.0],
                [385.0, 10.0, 40.0],
                [0.0, -375.0, -20.0],
                [-385.0, 10.0, -80.0],
                [-40.0, 395.0, -150.0],
                [760.0, 400.0, -290.0],
                [1700.0, 400.0, -460.0],
            ]
            .map(|p| (p, 90.0))
            .to_vec(),
        }
    }
}

fn fitted(comp: &Composition) -> f64 {
    let sides = [comp.width, comp.height].map(f64::from);
    (sides[0] / FRAME[0]).min(sides[1] / FRAME[1])
}

#[must_use]
pub fn lay(
    doc: &Arc<Document>,
    comp: &Composition,
    layer: &Layer,
    path: NewPath,
) -> Option<Vec<Op>> {
    let (scale, [w, h]) = (fitted(comp), [comp.width, comp.height].map(f64::from));
    let t = layer.in_point.0.to_f64().max(0.0);
    let context = comp_context(doc, comp, t);
    let read = context_reader(&context, t);
    let solves = crate::track::solve_store().map(|store| (doc, store));
    let within = parent_space(comp, layer, t, &read, solves).and_then(|parent| parent.invert());
    let placed = |([x, y, z], roll): ([f64; 3], f64)| {
        let at = (w / 2.0 + x * scale, h / 2.0 + y * scale, z * scale);
        let (x, y, z) = within.as_ref().map_or(at, |within| within.point(at));
        ([x, y, z].map(|v| (v * 100.0).round() / 100.0), roll)
    };
    let spots: Spots = path.spots().into_iter().map(placed).collect();
    laid(comp, layer, &spots)
}

#[must_use]
pub fn drawn(comp: &Composition, layer: &Layer, points: &[[f64; 3]]) -> Option<Vec<Op>> {
    if points.len() < 2 {
        return Some(crate::extrude::in_depth(comp.id, layer));
    }
    let sound = points.iter().flatten().all(|v| v.is_finite());
    sound.then(|| laid(comp, layer, &upright(points)))?
}

pub fn follow(strip: &mut EffectInstance, comp: &Composition, path: Option<NewPath>) {
    let suits = |width: f64| (width * fitted(comp)).round().max(1.0);
    let ours = |width: f64| {
        let rest = std::iter::once(300.0).chain([suits(300.0)]);
        rest.chain(NewPath::ALL.map(|path| suits(path.width())))
            .any(|w| w == width)
    };
    for p in &mut strip.params {
        match (p.id.as_str(), &mut p.value) {
            ("follow", EffectValue::Choice(on)) => *on = MOTION_PATH,
            ("direction", EffectValue::Choice(way)) => *way = HORIZONTAL,
            ("width", EffectValue::Float(row)) => {
                if let Animation::Static(held) = row.animation.base_mut() {
                    if ours(*held) {
                        *held = suits(path.map_or(300.0, NewPath::width));
                    }
                }
            }
            _ => {}
        }
    }
}

#[must_use]
pub fn set_effects(comp: Uuid, layer: &Layer, effects: Vec<EffectInstance>) -> Op {
    let on = |list: &[EffectInstance]| list.iter().any(|e| live(e) && bed::follows(e));
    let arrives = !on(&layer.effects) && on(&effects) && !layer.is_adjustment();
    let set = particulate::rows::set_effects(comp, layer, effects);
    let depth = match arrives {
        true => crate::extrude::in_depth(comp, layer),
        false => Vec::new(),
    };
    match depth.is_empty() {
        true => set,
        false => Op::Batch {
            ops: std::iter::once(set).chain(depth).collect(),
        },
    }
}

fn laid(comp: &Composition, layer: &Layer, spots: &Spots) -> Option<Vec<Op>> {
    let points: Vec<[f64; 3]> = spots.iter().map(|(at, _)| *at).collect();
    let times = times(comp, layer, &points)?;
    let keyed = |value: &dyn Fn(usize) -> f64, side: SideInterp| {
        let key = |(i, time): (usize, &Rational)| Keyframe {
            time: *time,
            value: value(i),
            interp_in: side,
            interp_out: side,
        };
        Animation::Keyframed(times.iter().enumerate().map(key).collect())
    };
    let level = spots.windows(2).all(|pair| pair[0].1 == pair[1].1);
    let roll = match level {
        true => Animation::Static(spots.first()?.1),
        false => keyed(&|i| spots[i].1, EASY_EASE),
    };
    let axis = |k: usize| keyed(&|i| points[i][k], SideInterp::Linear);
    let mut ops = crate::extrude::in_depth(comp.id, layer);
    for (prop, animation) in [
        (TransformProp::PositionX, axis(0)),
        (TransformProp::PositionY, axis(1)),
        (TransformProp::PositionZ, axis(2)),
        (TransformProp::RotationX, roll),
    ] {
        ops.extend(transform_ops(comp.id, layer, prop, animation, None));
    }
    ops.push(Op::SetLayerMotionPath {
        comp: comp.id,
        layer: layer.id,
        path: MotionPath::Curved,
    });
    Some(ops)
}

fn times(comp: &Composition, layer: &Layer, points: &[[f64; 3]]) -> Option<Vec<Rational>> {
    let shares = shares(points)?;
    let rate = comp.frame_rate;
    let start = layer.start_offset.0;
    let seen = comp.duration.0;
    let from = rate.frame_from(layer.in_point).max(0);
    let shut = match layer.out_point.0 < seen {
        true => layer.out_point,
        false => crate::time::CompTime(seen),
    };
    let to = rate.frame_from(shut) - 1;
    let gaps = shares.len() as i64 - 1;
    if to <= from {
        return None;
    }
    let own = |at: Rational| at.checked_sub(start).ok();
    if to - from < gaps {
        let [a, b] = [from, to].map(|n| rate.time_of_frame(n).map(|t| t.0.to_f64()));
        let (a, b) = (a.ok()?, b.ok()?);
        return (0..=gaps)
            .map(|k| a + (b - a) * k as f64 / gaps as f64)
            .map(|t| own(Rational::from_f64_on_grid(t, FINER).ok()?))
            .collect();
    }
    let mut frames: Vec<i64> = shares
        .iter()
        .map(|share| from + (share * (to - from) as f64).round() as i64)
        .collect();
    for i in 1..frames.len() {
        frames[i] = frames[i].max(frames[i - 1] + 1);
    }
    for i in (0..frames.len()).rev() {
        frames[i] = frames[i].min(to - (frames.len() - 1 - i) as i64);
    }
    let time = |n: &i64| own(rate.time_of_frame(*n).ok()?.0);
    frames.iter().map(time).collect()
}

fn shares(points: &[[f64; 3]]) -> Option<Vec<f64>> {
    if points.len() < 2 {
        return None;
    }
    let axis = |k: usize| {
        let key = |(i, p): (usize, &[f64; 3])| {
            Some(Keyframe {
                time: Rational::new(i as i64, 1).ok()?,
                value: p[k],
                interp_in: SideInterp::Linear,
                interp_out: SideInterp::Linear,
            })
        };
        let keys: Option<Vec<_>> = points.iter().enumerate().map(key).collect();
        let mut row = Property::fixed(0.0);
        row.animation = Animation::Keyframed(keys?);
        Some(row)
    };
    let trail = Trail::of(
        &TransformGroup {
            position_x: axis(0)?,
            position_y: axis(1)?,
            position_z: axis(2)?,
            motion_path: MotionPath::Curved,
            ..TransformGroup::default()
        },
        false,
    )?;
    let mut far = vec![0.0; points.len()];
    let mut run = 0.0;
    for (pair, along) in trail.points.windows(2).zip(trail.along.iter().skip(1)) {
        let step = [0, 1, 2].map(|k| pair[1][k] - pair[0][k]);
        run += step.iter().map(|v| v * v).sum::<f64>().sqrt();
        if along.fract() == 0.0 {
            if let Some(far) = far.get_mut(*along as usize) {
                *far = run;
            }
        }
    }
    (run > 1e-6).then(|| far.iter().map(|at| at / run).collect())
}
