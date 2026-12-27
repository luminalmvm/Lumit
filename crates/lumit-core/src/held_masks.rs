use crate::anim::SideInterp;
use crate::fit::fewest;
use crate::mask::{BezierPath, PathKeyframe, Vertex};
use crate::model::{art_shift, Layer};
use crate::time::{FrameRate, Rational};

const MOST_FRAMES: usize = 20_000;
const CLOSE_PX: f64 = 0.01;

pub fn hold_to_a_fixed_point(layer: &mut Layer, rate: FrameRate) {
    if layer.masks.is_empty() {
        return;
    }
    let frames = rate.frame_at(layer.in_point)..=rate.frame_from(layer.out_point);
    let travel: Vec<(Rational, (f64, f64))> = frames
        .take(MOST_FRAMES)
        .filter_map(|n| {
            let comp = rate.time_of_frame(n).ok()?.0;
            let local = comp.checked_sub(layer.start_offset.0).ok()?;
            Some((local, art_shift(layer, local.to_f64())))
        })
        .collect();
    let still = |d: &(f64, f64)| d.0.abs() <= CLOSE_PX && d.1.abs() <= CLOSE_PX;
    if travel.iter().all(|(_, d)| still(d)) {
        return;
    }
    for mask in &mut layer.masks {
        let paths: Vec<(Rational, BezierPath)> = travel
            .iter()
            .map(|(at, (dx, dy))| {
                let mut path = mask.path_at(at.to_f64()).into_owned();
                for vertex in &mut path.vertices {
                    vertex.pos.0 -= dx;
                    vertex.pos.1 -= dy;
                }
                (*at, path)
            })
            .collect();
        let keep = kept(&paths);
        mask.path_keys = paths
            .into_iter()
            .zip(keep)
            .filter(|(_, keep)| *keep)
            .map(|((time, path), _)| PathKeyframe {
                time,
                path,
                interp_in: SideInterp::Linear,
                interp_out: SideInterp::Linear,
            })
            .collect();
        if let Some(first) = mask.path_keys.first() {
            mask.path = first.path.clone();
        }
    }
}

fn kept(paths: &[(Rational, BezierPath)]) -> Vec<bool> {
    let shape = |p: &BezierPath| (p.vertices.len(), p.closed);
    let alike = paths.windows(2).all(|w| match w {
        [(_, a), (_, b)] => shape(a) == shape(b),
        _ => true,
    });
    if !alike {
        return vec![true; paths.len()];
    }
    let samples: Vec<(f64, Vec<f64>)> = paths
        .iter()
        .map(|(at, path)| {
            (
                at.to_f64(),
                path.vertices.iter().flat_map(numbers).collect(),
            )
        })
        .collect();
    let count = samples.first().map_or(0, |(_, v)| v.len());
    fewest(&samples, &vec![CLOSE_PX; count])
}

fn numbers(v: &Vertex) -> [f64; 6] {
    [
        v.pos.0,
        v.pos.1,
        v.tan_in.0,
        v.tan_in.1,
        v.tan_out.0,
        v.tan_out.1,
    ]
}
