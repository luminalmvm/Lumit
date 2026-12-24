use lumit_core::anim::{Animation, Keyframe, Property as LumProperty, SideInterp};
use lumit_core::mask::{BezierPath, Mask, MaskMode, PathKeyframe, Vertex};
use uuid::Uuid;

use crate::capture::{Property, Shape};
use crate::report::{ItemPath, Outcome, Reason};

use super::props::{ae_map, child, display_name, group, match_name_of, scalar, still};
use super::Conv;

/// Every mask on the layer, in AE's own order.
pub(super) fn masks(conv: &mut Conv<'_>, path: &ItemPath, props: &[Property]) -> Vec<Mask> {
    group(props, "ADBE Mask Parade")
        .iter()
        .filter_map(|node| mask(conv, path, node))
        .collect()
}

fn mask(conv: &mut Conv<'_>, path: &ItemPath, node: &Property) -> Option<Mask> {
    let facts = node.mask.clone()?;
    let name = display_name(node, match_name_of(node)).to_string();
    let here = path.property(&name);
    let props = node.children();

    let mode = match facts.mode.as_deref() {
        Some("NONE") => MaskMode::None,
        Some("SUBTRACT") => MaskMode::Subtract,
        Some("INTERSECT") => MaskMode::Intersect,
        Some("DIFFERENCE") => MaskMode::Difference,
        Some("LIGHTEN") => MaskMode::Lighten,
        Some("DARKEN") => MaskMode::Darken,
        _ => MaskMode::Add,
    };

    if facts.roto_bezier == Some(true) {
        conv.report.row(
            here.clone(),
            Outcome::Adjusted,
            Reason::MaskRotoBezierFlattened,
        );
    }

    // AE feathers separately in x and y; Lumit has one width.
    let (fx, fy) = (
        still(props, "ADBE Mask Feather", 0).unwrap_or(0.0),
        still(props, "ADBE Mask Feather", 1).unwrap_or(0.0),
    );
    if (fx - fy).abs() > 1e-9 {
        conv.report.row(
            here.clone(),
            Outcome::Adjusted,
            Reason::MaskFeatherAxesDiffer { x: fx, y: fy },
        );
    }

    let shape = child(props, "ADBE Mask Shape");
    if let Some(node) = shape.filter(|node| super::props::expressed(node)) {
        conv.report.row(
            here.property(display_name(node, "Mask Path")),
            Outcome::Adjusted,
            Reason::ShapeOperatorNotCarried {
                name: "The expression".to_string(),
            },
        );
    }
    let keyed: Vec<(PathKeyframe, Shape)> = shape
        .and_then(|node| node.keyframes.as_deref())
        .map(|keys| {
            keys.iter()
                .filter_map(|key| {
                    let shape: Shape = serde_json::from_value(key.v.clone()?).ok()?;
                    let frame = PathKeyframe {
                        time: conv.layer_time(key.t?),
                        path: bezier(&shape),
                        interp_in: super::props::path_side(
                            key.in_interp.as_deref(),
                            key.in_ease.as_deref(),
                        ),
                        interp_out: super::props::path_side(
                            key.out_interp.as_deref(),
                            key.out_ease.as_deref(),
                        ),
                    };
                    Some((frame, shape))
                })
                .collect()
        })
        .unwrap_or_default();
    let still_shape = shape
        .and_then(crate::capture::Property::shape)
        .or_else(|| keyed.first().map(|(_, shape)| shape.clone()));
    let still_path = still_shape.as_ref().map(bezier).unwrap_or(BezierPath {
        vertices: Vec::new(),
        closed: true,
    });
    let uniform = (fx + fy) / 2.0;
    let (feather, vertex_feather) = match feather_widths(uniform, still_shape.as_ref(), &keyed) {
        Some(widths) => {
            conv.report.row(
                here.clone(),
                Outcome::Adjusted,
                Reason::MaskFeatherPointsApproximated,
            );
            widths
        }
        None => (feather(conv, &here, props, uniform), Vec::new()),
    };
    let path_keys: Vec<PathKeyframe> = keyed.into_iter().map(|(frame, _)| frame).collect();

    conv.report.imported();
    Some(Mask {
        id: Uuid::now_v7(),
        name,
        path: still_path,
        path_keys,
        inverted: facts.inverted.unwrap_or(false),
        opacity: scalar(conv, &here, props, "ADBE Mask Opacity", 0, 100.0),
        mode,
        feather,
        vertex_feather,
        expansion: scalar(conv, &here, props, "ADBE Mask Offset", 0, 0.0),
        colour: facts.colour.as_deref().and_then(|c| match *c {
            [r, g, b] => Some([r, g, b].map(|v| (v * 255.0).round() as u8)),
            _ => None,
        }),
        extra: ae_map(vec![
            ("mode", serde_json::json!(facts.mode)),
            ("feather", serde_json::json!([fx, fy])),
            ("colour", serde_json::json!(facts.colour)),
        ]),
    })
}

fn feather(conv: &mut Conv<'_>, here: &ItemPath, props: &[Property], uniform: f64) -> LumProperty {
    let mut across = scalar(conv, here, props, "ADBE Mask Feather", 0, uniform);
    match &mut across.animation {
        Animation::Static(value) => *value = uniform,
        Animation::Keyframed(across) => {
            let down = scalar(conv, here, props, "ADBE Mask Feather", 1, uniform);
            let Animation::Keyframed(down) = down.animation else {
                return LumProperty::fixed(uniform);
            };
            for (x, y) in across.iter_mut().zip(down) {
                x.value = (x.value + y.value) / 2.0;
                for (x, y) in [
                    (&mut x.interp_in, y.interp_in),
                    (&mut x.interp_out, y.interp_out),
                ] {
                    if let (SideInterp::Bezier { speed, .. }, SideInterp::Bezier { speed: y, .. }) =
                        (x, y)
                    {
                        *speed = (*speed + y) / 2.0;
                    }
                }
            }
        }
        Animation::Expression(_) => {}
    }
    across
}

fn feather_widths(
    uniform: f64,
    still: Option<&Shape>,
    keyed: &[(PathKeyframe, Shape)],
) -> Option<(LumProperty, Vec<LumProperty>)> {
    let frames: Vec<Option<Vec<f64>>> = if keyed.is_empty() {
        vec![still.and_then(|shape| vertex_widths(shape, uniform))]
    } else {
        keyed
            .iter()
            .map(|(_, shape)| vertex_widths(shape, uniform))
            .collect()
    };
    if frames.iter().all(Option::is_none) {
        return None;
    }
    let count = frames.iter().flatten().map(Vec::len).max().unwrap_or(0);
    let rows: Vec<LumProperty> = (0..count)
        .map(|i| {
            let values: Vec<f64> = frames
                .iter()
                .map(|frame| {
                    frame
                        .as_ref()
                        .and_then(|widths| widths.get(i))
                        .copied()
                        .unwrap_or(uniform)
                })
                .collect();
            let first = values.first().copied().unwrap_or(uniform);
            if values.iter().all(|v| *v == first) {
                return LumProperty::fixed(first);
            }
            let mut keys: Vec<Keyframe> = keyed
                .iter()
                .zip(values)
                .map(|((frame, _), value)| Keyframe {
                    time: frame.time,
                    value,
                    interp_in: frame.interp_in,
                    interp_out: frame.interp_out,
                })
                .collect();
            keys.sort_by_key(|k| k.time);
            keys.dedup_by(|a, b| a.time == b.time);
            LumProperty {
                animation: Animation::Keyframed(keys),
                extra: serde_json::Map::new(),
            }
        })
        .collect();
    match rows.first() {
        Some(first) if rows.iter().all(|row| row == first) => Some((first.clone(), Vec::new())),
        _ => Some((LumProperty::fixed(uniform), rows)),
    }
}

fn vertex_widths(shape: &Shape, uniform: f64) -> Option<Vec<f64>> {
    let path = bezier(shape);
    let count = path.vertices.len();
    let segments = if path.closed {
        count
    } else {
        count.saturating_sub(1)
    };
    let next = |i: usize| path.vertices.get(i + 1).or(path.vertices.first());
    let length = |i: usize| match (path.vertices.get(i), next(i)) {
        (Some(a), Some(b)) => (b.pos.0 - a.pos.0).hypot(b.pos.1 - a.pos.1),
        _ => 0.0,
    };
    let mut starts = Vec::with_capacity(count);
    let mut total = 0.0;
    for i in 0..count {
        starts.push(total);
        if i < segments {
            total += length(i);
        }
    }
    let points: Vec<(f64, f64)> = shape
        .feather_points
        .iter()
        .filter_map(|point| {
            let (seg, rel, radius) = (*point.first()?, *point.get(1)?, *point.get(2)?);
            if !(seg.is_finite() && rel.is_finite() && radius.is_finite()) || seg < 0.0 {
                return None;
            }
            let seg = seg as usize;
            if seg >= segments {
                return None;
            }
            Some((starts.get(seg)? + rel.clamp(0.0, 1.0) * length(seg), radius))
        })
        .collect();
    if points.is_empty() {
        return None;
    }
    let gap = |a: f64, b: f64| {
        let d = (a - b).abs();
        if path.closed {
            d.min(total - d)
        } else {
            d
        }
    };
    let nearest = |at: f64, inner: bool| {
        points
            .iter()
            .filter(|(_, radius)| (*radius < 0.0) == inner)
            .min_by(|a, b| gap(at, a.0).total_cmp(&gap(at, b.0)))
            .map_or(0.0, |(_, radius)| radius.abs())
    };
    Some(
        starts
            .iter()
            .map(|&at| uniform + nearest(at, false) + nearest(at, true))
            .collect(),
    )
}

pub(super) fn bezier(shape: &Shape) -> BezierPath {
    let point = |list: &[Vec<f64>], i: usize| {
        list.get(i).map_or((0.0, 0.0), |p| {
            (
                p.first().copied().unwrap_or(0.0),
                p.get(1).copied().unwrap_or(0.0),
            )
        })
    };
    BezierPath {
        vertices: (0..shape.vertices.len())
            .map(|i| Vertex {
                pos: point(&shape.vertices, i),
                tan_in: point(&shape.in_tangents, i),
                tan_out: point(&shape.out_tangents, i),
            })
            .collect(),
        closed: shape.closed.unwrap_or(true),
    }
}
