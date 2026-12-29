use super::*;

fn seen_keys(property: &lumit_core::anim::Property) -> Vec<lumit_core::anim::Keyframe> {
    let (times, laned) = lumit_core::anim::lanes::key_times(&[property]);
    match property.animation.base() {
        _ if laned => property.keys_at(&times),
        lumit_core::anim::Animation::Keyframed(keys) => keys.clone(),
        _ => Vec::new(),
    }
}

/// The edits that take `tr`'s Orientation from `from` to `to` at the moment
/// of a reparent. A still one is written as it is; a keyed one has every key
/// turned by the same turn, so its whole move comes along, with all three
/// angles keyed together as After Effects keys them.
pub(super) fn orientation_edits(
    tr: &lumit_core::model::TransformGroup,
    from: (f64, f64, f64),
    to: (f64, f64, f64),
) -> Vec<(
    lumit_core::model::TransformProp,
    lumit_core::anim::Animation,
)> {
    use lumit_core::anim::{Animation, Keyframe, SideInterp};
    use lumit_core::model::TransformProp as P;
    const AXES: [P; 3] = [P::OrientationX, P::OrientationY, P::OrientationZ];

    // The f64 maths is exact well past a thousandth; past that it is noise.
    let differs = |a: f64, b: f64| ((a - b) * 1e3).round() != 0.0;
    if !(differs(from.0, to.0) || differs(from.1, to.1) || differs(from.2, to.2)) {
        return Vec::new();
    }
    let lanes = tr.orientation.each_ref().map(seen_keys);
    let mut times: Vec<_> = lanes.iter().flatten().map(|k| k.time).collect();
    times.sort();
    times.dedup();
    if times.is_empty() {
        let to = [to.0, to.1, to.2];
        return (0..3)
            .filter(|&i| differs(tr.orientation[i].value_at(0.0), to[i]))
            .map(|i| {
                let to = Animation::Static(to[i]);
                (AXES[i], tr.orientation[i].seen_as(to, 0.0))
            })
            .collect();
    }
    let turned: Vec<_> = times
        .iter()
        .map(|time| {
            let lt = time.to_f64();
            let o = tr.orientation_at(lt, &|p| p.value_at(lt));
            let o = lumit_core::camera::orientation_turned(o, from, to);
            [o.0, o.1, o.2]
        })
        .collect();
    // A key an angle didn't have borrows another's ease, but not its speed,
    // which belonged to that one angle.
    let borrowed = |side: SideInterp| match side {
        SideInterp::Bezier { speed, .. } if speed != 0.0 => SideInterp::Linear,
        other => other,
    };
    (0..3)
        .map(|i| {
            let keys = times
                .iter()
                .zip(&turned)
                .map(|(&time, o)| {
                    let own = lanes[i].iter().find(|k| k.time == time);
                    let (interp_in, interp_out) = match own {
                        Some(k) => (k.interp_in, k.interp_out),
                        None => lanes
                            .iter()
                            .find_map(|lane| lane.iter().find(|k| k.time == time))
                            .map_or((SideInterp::Linear, SideInterp::Linear), |k| {
                                (borrowed(k.interp_in), borrowed(k.interp_out))
                            }),
                    };
                    Keyframe {
                        time,
                        value: o[i],
                        interp_in,
                        interp_out,
                    }
                })
                .collect();
            (
                AXES[i],
                tr.orientation[i].seen_as(Animation::Keyframed(keys), 0.0),
            )
        })
        .collect()
}

/// [`reparented`] for a camera or a light, which has no scale or anchor of its
/// own: the eye, the Orientation and an aimed one's point of interest, carried
/// out of the old parent's space and into the new one's.
///
/// As After Effects does it, every key is carried through the same two parents
/// as they stand at `t_comp`, so a keyed camera keeps its whole move. The
/// channels are carried together as one eye, so a key on any of them is a key
/// on all of them, and a key already there keeps its ease.
pub(super) fn reparented_eye(
    comp: &lumit_core::model::Composition,
    layer: &lumit_core::model::Layer,
    new_parent: Option<Uuid>,
    t_comp: f64,
    context: &Arc<ExpressionContext>,
) -> Vec<(
    lumit_core::model::TransformProp,
    lumit_core::anim::Animation,
)> {
    use lumit_core::anim::{Animation, Keyframe, SideInterp};
    use lumit_core::camera::{place, Eye};
    use lumit_core::model::{parent_space, LayerKind, TransformProp as P};

    let identity = place(
        (0.0, 0.0, 0.0),
        (0.0, 0.0, 0.0),
        (100.0, 100.0, 100.0),
        (0.0, 0.0, 0.0),
    );
    let read = lumit_core::model::context_reader(context, t_comp);
    let solves = crate::track::solves_for(&context.document);
    let was = parent_space(comp, layer, t_comp, &read, solves).unwrap_or(identity);
    let now = match new_parent.and_then(|id| comp.layers.iter().find(|l| l.id == id)) {
        Some(parent) => lumit_core::model::layer_space(comp, parent, t_comp, &read, solves),
        None => identity,
    };
    if was == now {
        return Vec::new();
    }
    let Some(carry) = now.invert().map(|back| was.within(&back)) else {
        return Vec::new();
    };
    let two_node = match &layer.kind {
        LayerKind::Camera { options, .. } => options.two_node,
        LayerKind::Light { light } => light.two_node,
        _ => false,
    };
    // The rows stay and the Orientation takes the turn, as on any 3D layer,
    // unless an expression drives the Orientation.
    let reorient = !layer
        .transform
        .orientation
        .iter()
        .any(|p| p.animation.has_expression());
    let mut props = vec![P::PositionX, P::PositionY, P::PositionZ];
    if reorient {
        props.extend([P::OrientationX, P::OrientationY, P::OrientationZ]);
    } else {
        props.extend([P::RotationX, P::RotationY, P::Rotation]);
    }
    if two_node {
        props.extend([P::PoiX, P::PoiY, P::PoiZ]);
    }
    let ae_order = layer.transform.after_effects_order;
    let carried = |lt: f64| {
        let at = |prop: P| {
            layer
                .prop(prop)
                .map_or(0.0, |p| p.value_at_with_context(lt, context.clone()))
        };
        let o = layer
            .transform
            .orientation_at(lt, &|p| p.value_at_with_context(lt, context.clone()));
        let rows = (at(P::RotationX), at(P::RotationY), at(P::Rotation));
        let eye = carry.carry(Eye {
            position: (at(P::PositionX), at(P::PositionY), at(P::PositionZ)),
            rotation_deg: lumit_core::camera::oriented(o, rows, ae_order),
            point_of_interest: two_node.then(|| (at(P::PoiX), at(P::PoiY), at(P::PoiZ))),
        });
        let poi = eye.point_of_interest.unwrap_or_default();
        let (p, r) = if reorient {
            let o = lumit_core::camera::reoriented(eye.rotation_deg, rows, ae_order, o);
            (eye.position, o)
        } else {
            let rows = lumit_core::camera::unoriented(o, eye.rotation_deg, ae_order, rows);
            (eye.position, rows)
        };
        [p.0, p.1, p.2, r.0, r.1, r.2, poi.0, poi.1, poi.2]
    };
    let slot = |prop: P| props.iter().position(|p| *p == prop).unwrap_or(0);
    // The f64 maths is exact well past a thousandth; past that it is noise.
    let differs = |a: f64, b: f64| ((a - b) * 1e3).round() != 0.0;

    let still = |property: &lumit_core::anim::Property| {
        let keyed = property.animation.has_expression() || !seen_keys(property).is_empty();
        let fixed = matches!(property.animation.base(), Animation::Static(_)) && !keyed;
        fixed.then(|| property.value_at(0.0))
    };
    let times_of = |props: &[P]| {
        let mut times: Vec<_> = props
            .iter()
            .filter_map(|&p| layer.prop(p))
            .flat_map(seen_keys)
            .map(|k| k.time)
            .collect();
        times.sort();
        times.dedup();
        times
    };
    // Where the carry turns every key alike, which it does unless an aim or a
    // stretched parent bends it, the Orientation keeps its own keys and a
    // still one stays still.
    let lt = lumit_core::time::layer_time(t_comp, layer.start_offset.0);
    let read_o = |lt: f64| {
        layer
            .transform
            .orientation_at(lt, &|p| p.value_at_with_context(lt, context.clone()))
    };
    let (from, to) = {
        let v = carried(lt);
        (read_o(lt), (v[3], v[4], v[5]))
    };
    let mut all = props.clone();
    all.extend([P::RotationX, P::RotationY, P::Rotation]);
    let alike = reorient
        && times_of(&all).iter().all(|time| {
            let (lt, v) = (time.to_f64(), carried(time.to_f64()));
            let want = lumit_core::camera::orientation_turned(read_o(lt), from, to);
            lumit_core::camera::turn_between_deg((v[3], v[4], v[5]), want) < 1e-3
        });
    let mut edits = if alike {
        orientation_edits(&layer.transform, from, to)
    } else {
        Vec::new()
    };
    let channels: Vec<_> = props
        .iter()
        .filter(|p| !(alike && matches!(p, P::OrientationX | P::OrientationY | P::OrientationZ)))
        .filter_map(|&p| Some((p, layer.prop(p)?)))
        .collect();
    let lanes: Vec<Vec<Keyframe>> = channels.iter().map(|(_, p)| seen_keys(p)).collect();
    let mut times: Vec<_> = lanes.iter().flatten().map(|k| k.time).collect();
    times.sort();
    times.dedup();

    let now = carried(lt);
    let laned = channels
        .iter()
        .any(|(_, p)| matches!(p.animation, Animation::Layered(_)));
    for (prop, property) in &channels {
        let (i, seen) = (
            slot(*prop),
            property.value_at_with_context(lt, context.clone()),
        );
        if property.animation.has_expression() && differs(seen, now[i]) {
            let gain = match i {
                0..=2 => carry.m[i][i],
                6..=8 => carry.m[i - 6][i - 6],
                _ => 1.0,
            };
            let animation = property.corrected(gain, now[i], lt, context);
            edits.extend(animation.map(|a| (*prop, a)));
        }
    }
    if times.is_empty() {
        for (prop, property) in &channels {
            if let Some(v) = still(property) {
                let to = now[slot(*prop)];
                if differs(v, to) {
                    edits.push((*prop, property.seen_as(Animation::Static(to), lt)));
                }
            }
        }
        return edits;
    }
    // A key already here lends its ease, unless that ease carries a speed of
    // its own that belonged to the one axis.
    let side = |side: SideInterp| match side {
        SideInterp::Bezier { speed, .. } if speed != 0.0 => SideInterp::Linear,
        other => other,
    };
    let holds = |lane: &[Keyframe], time| {
        lane.iter()
            .rev()
            .find(|k| k.time <= time)
            .is_none_or(|k| k.is_hold() || lane.last().is_some_and(|last| last.time <= time))
    };
    // Position and the point of interest are points, so where all three axes
    // share a key, the speeds of their eases are carried as one vector.
    let pointed = |i: usize, time, pick: fn(&Keyframe) -> SideInterp| {
        let first = match i {
            0..=2 => 0,
            6..=8 => 6,
            _ => return None,
        };
        let eases: Option<Vec<(f64, f64)>> = (first..first + 3)
            .map(
                |axis| match lanes.get(axis)?.iter().find(|k| k.time == time).map(pick) {
                    Some(SideInterp::Bezier { speed, influence }) => Some((speed, influence)),
                    _ => None,
                },
            )
            .collect();
        let eases = eases?;
        let row = carry.m[i - first];
        Some(SideInterp::Bezier {
            speed: row[0] * eases[0].0 + row[1] * eases[1].0 + row[2] * eases[2].0,
            influence: eases[i - first].1,
        })
    };
    let values: Vec<_> = times.iter().map(|time| carried(time.to_f64())).collect();
    for ((prop, property), lane) in channels.iter().zip(&lanes) {
        if property.animation.has_expression() {
            continue;
        }
        let i = slot(*prop);
        let new: Vec<Keyframe> = times
            .iter()
            .zip(&values)
            .map(|(&time, v)| {
                let here = lane.iter().find(|k| k.time == time);
                let interp_out = if lanes.iter().all(|l| holds(l, time)) {
                    SideInterp::Hold
                } else if let Some(ease) = pointed(i, time, |k| k.interp_out) {
                    ease
                } else {
                    match here.map(|k| side(k.interp_out)) {
                        Some(SideInterp::Hold) | None => SideInterp::Linear,
                        Some(other) => other,
                    }
                };
                let interp_in = pointed(i, time, |k| k.interp_in)
                    .unwrap_or_else(|| here.map_or(SideInterp::Linear, |k| side(k.interp_in)));
                Keyframe {
                    time,
                    value: v[i],
                    interp_in,
                    interp_out,
                }
            })
            .collect();
        if let Some(v) = still(property) {
            let first = new.first().map_or(v, |k| k.value);
            if new.iter().all(|k| !differs(k.value, first)) {
                if differs(first, v) {
                    edits.push((*prop, property.seen_as(Animation::Static(first), lt)));
                }
                continue;
            }
        }
        let same = new
            .iter()
            .all(|k| !differs(k.value, property.value_at(k.time.to_f64())));
        if !same {
            let animation = property.seen_as(Animation::Keyframed(new), lt);
            let animation = match laned && !(3..6).contains(&i) {
                true => animation.landed(now[i], lt),
                false => animation,
            };
            edits.push((*prop, animation));
        }
    }
    edits
}

/// The animation that takes `property` from `from` to `to` at the moment of a
/// reparent, or `None` when it already reads right or an expression drives
/// it. `gain` is what a keyed property's other keys are scaled by; `None` is
/// a scale, which goes by its own ratio.
pub(super) fn made_up(
    property: &lumit_core::anim::Property,
    (from, to): (f64, f64),
    turns: bool,
    gain: Option<f64>,
    (lt, context): (f64, &Arc<ExpressionContext>),
) -> Option<lumit_core::anim::Animation> {
    use lumit_core::anim::Animation;

    let mut delta = to - from;
    if turns {
        // The nearest way round, so a layer three turns in stays there.
        delta = (delta + 180.0).rem_euclid(360.0) - 180.0;
    }
    // The matrices are f32. Past a thousandth it is their noise.
    let delta = (delta * 1e3).round() / 1e3;
    if delta == 0.0 || !delta.is_finite() {
        return None;
    }
    let gain = gain.unwrap_or((from + delta) / from);
    let to = from + delta;
    match &property.animation {
        Animation::Static(v) => Some(Animation::Static(v + delta)),
        laned if laned.has_expression() => property.corrected(gain, to, lt, context),
        keyed => {
            lumit_core::anim::remapped(keyed, gain, to - gain * from).map(|a| a.landed(to, lt))
        }
    }
}

/// A 3×3 inverse, or `None` when the matrix is singular — a layer scaled to
/// nothing, or turned exactly edge-on. An engine crate answers the degenerate
/// case rather than dividing by nought (14-ENGINEERING-RULES §4), and `None`
/// here reads as the flat projection, which draws the particles unprojected on
/// a layer that is drawing no pixels anyway.
pub(super) fn invert3(m: &[[f32; 3]; 3]) -> Option<[[f32; 3]; 3]> {
    let c = |r: usize, k: usize| -> f32 {
        let (r0, r1) = ((r + 1) % 3, (r + 2) % 3);
        let (k0, k1) = ((k + 1) % 3, (k + 2) % 3);
        m[r0][k0] * m[r1][k1] - m[r0][k1] * m[r1][k0]
    };
    let det = m[0][0] * c(0, 0) + m[0][1] * c(0, 1) + m[0][2] * c(0, 2);
    if !det.is_finite() || det.abs() < 1e-12 {
        return None;
    }
    let inv_det = 1.0 / det;
    let mut out = [[0.0f32; 3]; 3];
    for (r, row) in out.iter_mut().enumerate() {
        for (k, v) in row.iter_mut().enumerate() {
            *v = c(k, r) * inv_det;
        }
    }
    Some(out)
}
