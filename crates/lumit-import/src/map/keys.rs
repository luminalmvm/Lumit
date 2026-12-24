use lumit_core::anim::{ae_ease, CubicSpan, Keyframe, SideInterp};

use super::props::match_name_of;
use crate::aep::props::keys::{axes_of, path_length, DEFAULT_INFLUENCE};
use crate::capture::{Ease, Keyframe as AeKey, Layer as AeLayer, Property};

const COLOUR_SPEED: f64 = 255.0;

pub(crate) fn on_comp_clock(ae: &AeLayer) -> AeLayer {
    let mut layer = ae.clone();
    let stretch = ae.stretch.unwrap_or(100.0) / 100.0;
    let known = stretch.is_finite() && stretch != 0.0;
    settle(&mut layer.properties, if known { stretch } else { 1.0 });
    layer
}

pub(crate) fn settle(properties: &mut [Property], stretch: f64) {
    for node in properties {
        let whole = match_name_of(node) == "ADBE Orientation";
        let colour = node.value_type.as_deref() == Some("colour");
        if let Some(keys) = node.keyframes.as_deref_mut() {
            for key in keys.iter_mut().filter(|_| !whole) {
                let axes = axes_of(key.v.as_ref()).len();
                for ease in [&mut key.in_ease, &mut key.out_ease].into_iter().flatten() {
                    let by = match (axes, ease.len()) {
                        (0, _) => 1.0,
                        (2.., 1) if colour => stretch.abs() * COLOUR_SPEED,
                        (2.., 1) => stretch.abs(),
                        _ => stretch,
                    };
                    for speed in ease.iter_mut().filter_map(|e| e.speed.as_mut()) {
                        *speed /= by;
                    }
                }
            }
            for at in 1..keys.len() {
                if held(&keys[at].in_interp) && !held(&keys[at - 1].out_interp) {
                    let axes = axes_of(keys[at].v.as_ref()).len();
                    let eases = keys[at].in_ease.as_ref().map_or(1, Vec::len);
                    if whole || axes == 0 || (axes > 1 && eases == 1) {
                        keys[at - 1].out_interp = keys[at].in_interp.clone();
                    } else {
                        jump(keys, at);
                    }
                }
            }
            if stretch < 0.0 {
                turn_round(keys);
            }
            rove(keys);
        }
        for inner in [&mut node.group, &mut node.separated].into_iter().flatten() {
            settle(inner, stretch);
        }
    }
}

fn held(side: &Option<String>) -> bool {
    side.as_deref() == Some("HOLD")
}

fn turn_round(keys: &mut [AeKey]) {
    keys.sort_by(|a, b| a.t.unwrap_or(0.0).total_cmp(&b.t.unwrap_or(0.0)));
    for key in keys.iter_mut() {
        std::mem::swap(&mut key.in_interp, &mut key.out_interp);
        std::mem::swap(&mut key.in_ease, &mut key.out_ease);
        std::mem::swap(&mut key.in_tangent, &mut key.out_tangent);
    }
    for at in 1..keys.len() {
        if held(&keys[at].in_interp) {
            jump(keys, at);
        }
    }
}

fn jump(keys: &mut [AeKey], at: usize) {
    if at == 1 || held(&keys[at - 1].in_interp) {
        keys[at - 1].v = keys[at].v.clone();
    }
    keys[at - 1].out_interp = keys[at].in_interp.clone();
}

fn rove(keys: &mut [AeKey]) {
    let mut from = 0;
    while from + 1 < keys.len() {
        let last = keys.len() - 1;
        let to = (from + 1..=last)
            .find(|&at| at == last || keys[at].roving != Some(true))
            .unwrap_or(last);
        if to > from + 1 {
            ease_once(&mut keys[from..=to]);
        }
        from = to;
    }
}
fn ease_once(run: &mut [AeKey]) {
    let last = run.len() - 1;
    let linear = |side: &Option<String>| side.as_deref() == Some("LINEAR");
    if held(&run[0].out_interp) || held(&run[last].in_interp) {
        return;
    }
    let straight = (linear(&run[0].out_interp), linear(&run[last].in_interp));
    let even = straight == (true, true);
    let interp = Some(if even { "LINEAR" } else { "BEZIER" }.to_string());
    for (at, key) in run.iter_mut().enumerate() {
        if at > 0 {
            key.in_interp.clone_from(&interp);
        }
        if at < last {
            key.out_interp.clone_from(&interp);
        }
    }
    let (Some(start), Some(end)) = (run[0].t, run[last].t) else {
        return;
    };
    if even || end <= start {
        return;
    }
    let handle = |tangent: &Option<Vec<f64>>| tangent.clone().unwrap_or_default();
    let length: f64 = (run.windows(2))
        .map(|pair| {
            let (a, b) = (axes_of(pair[0].v.as_ref()), axes_of(pair[1].v.as_ref()));
            path_length(
                &a,
                &handle(&pair[0].out_tangent),
                &b,
                &handle(&pair[1].in_tangent),
            )
        })
        .sum();
    let side = |ease: &Option<Vec<Ease>>, was_linear: bool| {
        let ease = ease.as_deref().and_then(|e| e.first());
        match ease {
            Some(ease) if !was_linear => (
                ease.speed.unwrap_or(0.0),
                ease.influence.unwrap_or(DEFAULT_INFLUENCE) / 100.0,
            ),
            _ => (length / (end - start), DEFAULT_INFLUENCE / 100.0),
        }
    };
    let (out_speed, out_reach) = side(&run[0].out_ease, straight.0);
    let (in_speed, in_reach) = side(&run[last].in_ease, straight.1);
    let mut rest = CubicSpan::from_ae(
        start, 0.0, end, length, out_speed, out_reach, in_speed, in_reach,
    );
    let ease = |side: SideInterp| match side {
        SideInterp::Bezier { speed, influence } => Some(vec![Ease {
            speed: Some(speed),
            influence: Some(influence * 100.0),
        }]),
        _ => None,
    };
    for at in 1..last {
        let (before, after) = rest.split_at(rest.solve_u(run[at].t.unwrap_or(start)));
        run[at - 1].out_ease = ease(before.out_side());
        run[at].in_ease = ease(before.in_side());
        rest = after;
    }
    run[last - 1].out_ease = ease(rest.out_side());
    run[last].in_ease = ease(rest.in_side());
}

const STRAIGHT_REACH: f64 = DEFAULT_INFLUENCE;

fn even_side(speed: f64) -> SideInterp {
    ae_ease(Some(speed), Some(STRAIGHT_REACH))
}
pub(crate) fn settle_mixed_sides(out: &mut [Keyframe], along_path: bool) {
    let eased = |side: SideInterp| matches!(side, SideInterp::Bezier { .. });
    for at in 1..out.len() {
        let (a, b) = (out[at - 1], out[at]);
        let seconds = b.time.to_f64() - a.time.to_f64();
        let even = even_side(if along_path {
            (b.value - a.value) / seconds
        } else {
            1.0
        });
        match (a.interp_out, b.interp_in) {
            (SideInterp::Linear, side) if eased(side) => out[at - 1].interp_out = even,
            (side, SideInterp::Linear) if eased(side) => out[at].interp_in = even,
            _ => {}
        }
    }
}
pub(crate) fn path_sides(keys: &[AeKey], at: usize) -> (SideInterp, SideInterp) {
    let one = |side: (&Option<String>, &Option<Vec<Ease>>),
               facing: Option<&AeKey>,
               theirs: Option<&String>| {
        let seconds = facing
            .and_then(|other| Some((other.t? - keys[at].t?).abs()))
            .filter(|s| *s > 0.0);
        match side.0.as_deref() {
            Some("HOLD") => SideInterp::Hold,
            Some("BEZIER") => {
                let ease = side.1.as_deref().and_then(|e| e.first());
                ae_ease(
                    ease.and_then(|e| Some(e.speed? / seconds?)).or(Some(0.0)),
                    ease.and_then(|e| e.influence),
                )
            }
            _ => match seconds {
                Some(s) if theirs.map(String::as_str) == Some("BEZIER") => even_side(1.0 / s),
                _ => SideInterp::Linear,
            },
        }
    };
    let Some(key) = keys.get(at) else {
        return (SideInterp::Linear, SideInterp::Linear);
    };
    let before = at.checked_sub(1).and_then(|n| keys.get(n));
    let after = keys.get(at + 1);
    (
        one(
            (&key.in_interp, &key.in_ease),
            before,
            before.and_then(|k| k.out_interp.as_ref()),
        ),
        one(
            (&key.out_interp, &key.out_ease),
            after,
            after.and_then(|k| k.in_interp.as_ref()),
        ),
    )
}
