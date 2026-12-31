use std::borrow::Cow;
use std::sync::Arc;

use super::ends::StrokeEnds;
use super::gradient::StrokeGradient;
use super::modifier::{
    Deform, ModifierKind, Morph, Offset, Repeater, ShapeEntry, ShapeGroup, ShapeModifier, Smooth,
    Trim, Twist,
};
use super::primitive::ShapePrimitive;
use super::{GradientStop, ShapeItem, Taper};
use crate::anim::{Animation, Property};
use crate::expression::ExpressionContext;

macro_rules! numbers {
    ($name:ident, $all:ident $(, $m:tt)?) => {
        fn $name(entries: &$($m)? [ShapeEntry], f: &mut dyn FnMut(&$($m)? Property)) -> bool {
            let mut plain = true;
            for entry in entries {
                plain &= match entry {
                    ShapeEntry::Group(ShapeGroup {
                        id: _,
                        name: _,
                        entries,
                        hidden: _,
                        extra,
                    }) => $name(entries, f) && extra.is_empty(),
                    ShapeEntry::Modifier(ShapeModifier {
                        id: _,
                        name: _,
                        hidden: _,
                        own: _,
                        kind,
                    }) => match kind {
                        ModifierKind::Repeat(Repeater {
                            copies,
                            offset,
                            anchor_x,
                            anchor_y,
                            position_x,
                            position_y,
                            rotation,
                            scale,
                            start_opacity,
                            end_opacity,
                            extra,
                        }) => {
                            $all!(f; copies, offset, anchor_x, anchor_y, position_x, position_y);
                            $all!(f; rotation, scale, start_opacity, end_opacity);
                            extra.is_empty()
                        }
                        ModifierKind::Trim(Trim {
                            start,
                            end,
                            offset,
                            extra,
                        }) => {
                            $all!(f; start, end, offset);
                            extra.is_empty()
                        }
                        ModifierKind::Offset(Offset { amount, extra })
                        | ModifierKind::Smooth(Smooth { amount, extra }) => {
                            f(amount);
                            extra.is_empty()
                        }
                        ModifierKind::Twist(Twist {
                            angle,
                            rotation,
                            axis,
                            centre_x,
                            centre_y,
                            extra,
                        }) => {
                            $all!(f; angle, rotation, axis, centre_x, centre_y);
                            extra.is_empty()
                        }
                        ModifierKind::Deform(Deform {
                            mode: _,
                            amount,
                            scale,
                            evolution,
                            seed,
                            detail,
                            extra,
                        }) => {
                            $all!(f; amount, scale, evolution, seed, detail);
                            extra.is_empty()
                        }
                        ModifierKind::Morph(Morph { mix, offset, extra }) => {
                            $all!(f; mix, offset);
                            extra.is_empty()
                        }
                    },
                    ShapeEntry::Item(ShapeItem {
                        id: _,
                        name: _,
                        path: _,
                        fill,
                        stroke,
                        stroke_width,
                        opacity,
                        dashes,
                        dash_offset,
                        gradient: _,
                        gradient_colour,
                        gradient_start_x,
                        gradient_start_y,
                        gradient_end_x,
                        gradient_end_y,
                        gradient_start_opacity,
                        gradient_end_opacity,
                        gradient_start_position,
                        gradient_end_position,
                        gradient_midpoints: _,
                        gradient_highlight,
                        gradient_highlight_angle,
                        gradient_stops,
                        gradient_mixing: _,
                        stroke_gradient,
                        path_keys: _,
                        path_expression: _,
                        combine: _,
                        taper,
                        stroke_ends,
                        keep_width: _,
                        pen: _,
                        primitive,
                        hidden: _,
                        fill_hidden: _,
                        stroke_hidden: _,
                        extra,
                    }) => {
                        let mut plain = extra.is_empty();
                        for channel in [fill, stroke, gradient_colour].into_iter().flatten().flatten()
                        {
                            f(channel);
                        }
                        for dash in dashes {
                            f(dash);
                        }
                        $all!(f; stroke_width, opacity, dash_offset, gradient_start_x);
                        $all!(f; gradient_start_y, gradient_end_x, gradient_end_y);
                        $all!(f; gradient_start_opacity, gradient_end_opacity);
                        $all!(f; gradient_start_position, gradient_end_position);
                        $all!(f; gradient_highlight, gradient_highlight_angle);
                        for GradientStop {
                            position,
                            colour,
                            opacity,
                            midpoint: _,
                        } in gradient_stops
                        {
                            for channel in colour {
                                f(channel);
                            }
                            $all!(f; position, opacity);
                        }
                        if let Some(StrokeGradient {
                            kind: _,
                            colour,
                            start_x,
                            start_y,
                            end_x,
                            end_y,
                            start_opacity,
                            end_opacity,
                            start_position,
                            end_position,
                            midpoints: _,
                            highlight,
                            highlight_angle,
                            stops,
                            mixing: _,
                            extra,
                        }) = stroke_gradient
                        {
                            plain &= extra.is_empty();
                            for channel in colour.into_iter().flatten() {
                                f(channel);
                            }
                            $all!(f; start_x, start_y, end_x, end_y, start_opacity, end_opacity);
                            $all!(f; start_position, end_position, highlight, highlight_angle);
                            for GradientStop {
                                position,
                                colour,
                                opacity,
                                midpoint: _,
                            } in stops
                            {
                                for channel in colour {
                                    f(channel);
                                }
                                $all!(f; position, opacity);
                            }
                        }
                        if let Some(Taper {
                            start,
                            end,
                            start_length,
                            end_length,
                            ease,
                            scope: _,
                        }) = taper
                        {
                            $all!(f; start, end, start_length, end_length, ease);
                        }
                        if let Some(ends) = stroke_ends {
                            let StrokeEnds {
                                cap: _,
                                join: _,
                                cap_roundness,
                                mitre_limit,
                            } = &$($m)? **ends;
                            $all!(f; cap_roundness, mitre_limit);
                        }
                        if let Some(ShapePrimitive {
                            kind: _,
                            position_x,
                            position_y,
                            width,
                            height,
                            roundness,
                            points,
                            rotation,
                            outer_radius,
                            inner_radius,
                            outer_roundness,
                            inner_roundness,
                            extra,
                        }) = primitive
                        {
                            plain &= extra.is_empty();
                            $all!(f; position_x, position_y, width, height, roundness, points);
                            $all!(f; rotation, outer_radius, inner_radius);
                            $all!(f; outer_roundness, inner_roundness);
                        }
                        plain
                    }
                };
            }
            plain
        }
    };
}

macro_rules! each {
    ($f:ident; $($number:expr),+) => { $($f($number);)+ };
}

numbers!(read_numbers, each);
numbers!(change_numbers, each, mut);

pub(super) fn at<'a>(
    settled: Cow<'a, [ShapeEntry]>,
    t: f64,
    context: &Arc<ExpressionContext>,
) -> Cow<'a, [ShapeEntry]> {
    let (mut moves, mut finite) = (false, true);
    let plain = read_numbers(&settled, &mut |p| match &p.animation {
        Animation::Static(v) => finite &= v.is_finite(),
        _ => moves = true,
    });
    if !plain || !finite {
        return through_json(settled, t, context);
    }
    if !moves {
        return settled;
    }
    let mut values = Vec::new();
    read_numbers(&settled, &mut |p| {
        if !matches!(p.animation, Animation::Static(_)) {
            values.push(p.value_in(t, context));
        }
    });
    if !values.iter().all(|v| v.is_finite()) {
        return settled;
    }
    let mut frozen = settled.into_owned();
    let mut values = values.into_iter();
    change_numbers(&mut frozen, &mut |p| {
        if !matches!(p.animation, Animation::Static(_)) {
            if let Some(v) = values.next() {
                *p = Property::fixed(v);
            }
        }
    });
    frozen.into()
}

fn through_json<'a>(
    settled: Cow<'a, [ShapeEntry]>,
    t: f64,
    context: &Arc<ExpressionContext>,
) -> Cow<'a, [ShapeEntry]> {
    use serde_json::Value;
    fn freeze(v: &mut Value, t: f64, context: &Arc<ExpressionContext>) -> bool {
        let moves = v
            .get("animation")
            .and_then(Value::as_object)
            .is_some_and(|a| !a.contains_key("Static"));
        if moves {
            if let Ok(p) = serde_json::from_value::<Property>(v.clone()) {
                *v = Value::from(p.value_at_with_context(t, context.clone()));
                return true;
            }
        }
        match v {
            Value::Object(map) => map
                .values_mut()
                .fold(false, |moved, v| freeze(v, t, context) | moved),
            Value::Array(list) => list
                .iter_mut()
                .fold(false, |moved, v| freeze(v, t, context) | moved),
            _ => false,
        }
    }
    let mut value = match serde_json::to_value(&*settled) {
        Ok(value) => value,
        Err(_) => return settled,
    };
    if !freeze(&mut value, t, context) {
        return settled;
    }
    let Ok(frozen) = serde_json::from_value::<Vec<ShapeEntry>>(value) else {
        return settled;
    };
    frozen.into()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::anim::{Keyframe, SideInterp};
    use crate::time::Rational;
    use serde_json::{json, Map, Value};

    fn context() -> Arc<ExpressionContext> {
        Arc::new(ExpressionContext {
            document: Arc::new(crate::model::Document::new()),
            comp: None,
            layer: None,
            comp_time: 0.7,
            current_depth: 0,
            inputs: None,
        })
    }

    fn keyed(seed: usize) -> Value {
        let key = |time: i64, value: f64| Keyframe {
            time: Rational::new(time, 1).unwrap(),
            value,
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        };
        let keys = vec![key(0, seed as f64 * 0.37), key(2, seed as f64 * 1.9 - 3.1)];
        serde_json::to_value(Property {
            animation: Animation::Keyframed(keys),
            extra: Map::new(),
        })
        .unwrap()
    }

    fn moving(v: &mut Value, every: usize, seen: &mut usize) {
        match v {
            Value::Number(n) if n.is_f64() => {
                *seen += 1;
                if seen.is_multiple_of(every) {
                    *v = keyed(*seen);
                }
            }
            Value::Object(map) => {
                for (name, v) in map.iter_mut() {
                    if name != "path" {
                        moving(v, every, seen);
                    }
                }
            }
            Value::Array(list) => list.iter_mut().for_each(|v| moving(v, every, seen)),
            _ => {}
        }
    }

    fn numbers(names: &[&str]) -> Map<String, Value> {
        let one = |(i, n): (usize, &&str)| ((*n).to_owned(), json!(i as f64 + 1.25));
        names.iter().enumerate().map(one).collect()
    }

    fn with(mut to: Value, more: Map<String, Value>) -> Value {
        to.as_object_mut().unwrap().extend(more);
        to
    }

    fn everything() -> Value {
        let id = "01a1d9aa-336e-7322-8827-03fc1c709cca";
        let colour = json!([0.5, 0.25, 0.125, 1.0]);
        let stops = json!([{"position": 10.0, "colour": colour, "opacity": 90.0}]);
        let modifier = |kind: &str, names: &[&str]| {
            let head = json!({"id": id, "name": kind, "modifier": kind});
            with(head, numbers(names))
        };
        let gradient = with(
            json!({"kind": 1, "colour": colour, "stops": stops}),
            numbers(&[
                "start_x",
                "start_y",
                "end_x",
                "end_y",
                "start_opacity",
                "end_opacity",
                "start_position",
                "end_position",
                "highlight",
                "highlight_angle",
            ]),
        );
        let primitive = with(
            json!({"kind": 1}),
            numbers(&[
                "position_x",
                "position_y",
                "width",
                "height",
                "roundness",
                "points",
                "rotation",
                "outer_radius",
                "inner_radius",
                "outer_roundness",
                "inner_roundness",
            ]),
        );
        let item = with(
            json!({
                "id": id, "name": "Item",
                "path": serde_json::to_value(crate::mask::Mask::rectangle(1.0, 2.0, 30.0, 20.0).path)
                    .unwrap(),
                "fill": colour, "stroke": colour, "gradient_colour": colour,
                "dashes": [3.0, 4.0], "gradient": 1, "gradient_stops": stops,
                "stroke_gradient": gradient, "primitive": primitive,
                "taper": numbers(&["start", "end", "start_length", "end_length", "ease"]),
                "stroke_ends": numbers(&["cap_roundness", "mitre_limit"]),
            }),
            numbers(&[
                "stroke_width",
                "opacity",
                "dash_offset",
                "gradient_start_x",
                "gradient_start_y",
                "gradient_end_x",
                "gradient_end_y",
                "gradient_start_opacity",
                "gradient_end_opacity",
                "gradient_start_position",
                "gradient_end_position",
                "gradient_highlight",
                "gradient_highlight_angle",
            ]),
        );
        let repeat = [
            "copies",
            "offset",
            "anchor_x",
            "anchor_y",
            "position_x",
            "position_y",
            "rotation",
            "scale",
            "start_opacity",
            "end_opacity",
        ];
        json!([
            item,
            {"id": id, "name": "Group", "entries": [item, modifier("smooth", &["amount"])]},
            modifier("repeat", &repeat),
            modifier("trim", &["start", "end", "offset"]),
            modifier("offset", &["amount"]),
            modifier("twist", &["angle", "rotation", "axis", "centre_x", "centre_y"]),
            modifier("deform", &["amount", "scale", "evolution", "seed", "detail"]),
            modifier("morph", &["mix", "offset"]),
        ])
    }

    #[test]
    fn every_number_freezes_as_it_does_through_the_file() {
        let context = context();
        for every in [1, 2, 3, 7, 40, 1000] {
            let mut art = everything();
            let mut seen = 0;
            moving(&mut art, every, &mut seen);
            assert!(seen > 90, "{seen}");
            let contents: Vec<ShapeEntry> = serde_json::from_value(art).unwrap();
            for t in [0.0, 0.7, 1.99, 5.0] {
                let quick = at(Cow::Borrowed(&contents), t, &context);
                let slow = through_json(Cow::Borrowed(&contents), t, &context);
                assert_eq!(quick, slow, "every {every} at {t}");
                let moved = matches!(quick, Cow::Owned(_));
                assert_eq!(moved, every < 1000);
                assert_eq!(moved, matches!(slow, Cow::Owned(_)));
                if every == 1 {
                    let left = read_numbers(&quick, &mut |p| {
                        assert!(matches!(p.animation, Animation::Static(_)));
                    });
                    assert!(left);
                }
            }
        }
    }
}
