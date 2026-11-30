use lumit_core::anim::{remapped, resolved_side, Animation, Keyframe, Property, SideInterp};
use lumit_core::expression::ExpressionContext;
use lumit_core::model::{Layer, TransformProp as P};
use lumit_core::time::Rational;
use std::sync::Arc;

pub(super) fn carried_position(
    layer: &Layer,
    carry: [[f32; 4]; 4],
    lt: f64,
    context: &Arc<ExpressionContext>,
) -> Vec<(P, Animation)> {
    let tr = &layer.transform;
    let props = [P::PositionX, P::PositionY, P::PositionZ];
    let lanes = [&tr.position_x, &tr.position_y, &tr.position_z];
    let axes = if layer.switches.three_d { 3 } else { 2 };
    let at = |axis: usize, t: f64| lanes[axis].value_at_with_context(t, context.clone());
    let mut edits = Vec::new();
    for i in 0..axes {
        let gain = |j: usize| f64::from(carry[j][i]);
        let offset = f64::from(carry[3][i]);
        let from: Vec<usize> = (0..axes)
            .filter(|&j| j == i || gain(j).abs() > 1e-6)
            .collect();
        let alone = from == [i];
        let unmoved = alone && (gain(i) - 1.0).abs() < 1e-6 && offset.abs() < 5e-4;
        if unmoved || matches!(lanes[i].animation, Animation::Expression(_)) {
            continue;
        }
        let moved = |t: f64| {
            let to = offset + from.iter().map(|&j| gain(j) * at(j, t)).sum::<f64>();
            let was = at(i, t);
            was + ((to - was) * 1e3).round() / 1e3
        };
        let mut times: Vec<Rational> = from
            .iter()
            .filter_map(|&j| match &lanes[j].animation {
                Animation::Keyframed(keys) => Some(keys),
                _ => None,
            })
            .flatten()
            .map(|k| k.time)
            .collect();
        times.sort();
        times.dedup();
        let animation = if times.is_empty() {
            let Animation::Static(v) = lanes[i].animation else {
                continue;
            };
            (moved(lt) != v).then(|| Animation::Static(moved(lt)))
        } else if alone {
            let was = at(i, lt);
            remapped(&lanes[i].animation, gain(i), moved(lt) - gain(i) * was)
        } else {
            let parts: Vec<(f64, Vec<Keyframe>)> = from
                .iter()
                .filter(|&&j| gain(j).abs() > 1e-6)
                .map(|&j| (gain(j), spread(lanes[j], &times, |t| at(j, t))))
                .collect();
            let own = spread(lanes[i], &times, |t| at(i, t));
            let keys: Vec<Keyframe> = (0..times.len())
                .map(|k| Keyframe {
                    time: times[k],
                    value: moved(times[k].to_f64()),
                    interp_in: match k.checked_sub(1) {
                        Some(span) => mixed(&parts, span, false).unwrap_or(own[k].interp_in),
                        None => own[k].interp_in,
                    },
                    interp_out: match times.get(k + 1) {
                        Some(_) => mixed(&parts, k, true).unwrap_or(own[k].interp_out),
                        None => own[k].interp_out,
                    },
                })
                .collect();
            match lanes[i].animation {
                Animation::Static(v) if keys.iter().all(|k| k.value == keys[0].value) => {
                    (keys[0].value != v).then(|| Animation::Static(keys[0].value))
                }
                _ => Some(Animation::Keyframed(keys)),
            }
        };
        edits.extend(animation.map(|a| (props[i], a)));
    }
    edits
}

fn spread(property: &Property, times: &[Rational], at: impl Fn(f64) -> f64) -> Vec<Keyframe> {
    let flat = |time: Rational| Keyframe {
        time,
        value: at(time.to_f64()),
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    let keys = match &property.animation {
        Animation::Keyframed(keys) if !keys.is_empty() => keys,
        _ => return times.iter().map(|&time| flat(time)).collect(),
    };
    let (first, last) = (keys[0].time, keys[keys.len() - 1].time);
    let mut split = property.clone();
    split.animation = Animation::Keyframed(
        (0..keys.len())
            .map(|i| Keyframe {
                interp_in: resolved_side(keys, i, false),
                interp_out: resolved_side(keys, i, true),
                ..keys[i]
            })
            .collect(),
    );
    for &time in times {
        split.insert_key_preserving_shape(time);
    }
    let mut out = match split.animation {
        Animation::Keyframed(out) if out.len() == times.len() => out,
        _ => return times.iter().map(|&time| flat(time)).collect(),
    };
    for k in 1..out.len() {
        if out[k].time <= first || out[k - 1].time >= last {
            out[k - 1].interp_out = SideInterp::Linear;
            out[k].interp_in = SideInterp::Linear;
        }
    }
    out
}

fn mixed(parts: &[(f64, Vec<Keyframe>)], span: usize, out: bool) -> Option<SideInterp> {
    let mut speed = 0.0;
    let mut influence = 0.0;
    let (mut moving, mut held, mut eased) = (0u32, 0u32, false);
    for (gain, keys) in parts {
        let (a, b) = (keys.get(span)?, keys.get(span + 1)?);
        let dt = b.time.to_f64() - a.time.to_f64();
        let chord = (b.value - a.value) / dt;
        let hold = a.is_hold();
        let flat =
            |side: SideInterp| !matches!(side, SideInterp::Bezier { speed, .. } if speed != 0.0);
        if a.value == b.value && (hold || (flat(a.interp_out) && flat(b.interp_in))) {
            continue;
        }
        moving += 1;
        held += u32::from(hold);
        let side = if out { a.interp_out } else { b.interp_in };
        match side {
            SideInterp::Bezier {
                speed: own,
                influence: reach,
            } => {
                eased = true;
                speed += gain * own;
                influence += reach;
            }
            _ => {
                speed += gain * chord;
                influence += 1.0 / 3.0;
            }
        }
    }
    if moving == 0 {
        return None;
    }
    Some(if held == moving {
        if out {
            SideInterp::Hold
        } else {
            SideInterp::Linear
        }
    } else if eased {
        SideInterp::Bezier {
            speed,
            influence: influence / f64::from(moving),
        }
    } else {
        SideInterp::Linear
    })
}
