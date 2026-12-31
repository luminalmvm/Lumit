use std::borrow::Cow;
use std::sync::Arc;

use uuid::Uuid;

use super::{colours, reach, wire, Ask, ReactionError, Row};
use crate::anim::Property;
use crate::expression::{ExpressionContext, OnLayer};
use crate::fx::drivers::driven_source_values;
use crate::fx::params::Value;
use crate::fx::registry::AudioTap;
use crate::fx::schema::PortType;
use crate::graph::{Edge, InputRef, LayerGraph, NodeRef, OutputRef};
use crate::group::retime::GroupClocks;
use crate::model::{Composition, Document, Layer, LayerKind};
use crate::shape::contents_bounds;
use crate::shape::modifier::{ModifierKind, ShapeEntry, ShapeModifier};
use crate::shape::ShapeItem;

pub const SUBJECT: Uuid = Uuid::from_u128(0x6c75_6d69_7400_7265_6163_7473_6861_7065);
const PREFIX: &str = "shape.";
const CORNER: &str = "reaction_corner";

#[must_use]
pub fn port(item: Uuid, value: &str) -> String {
    format!("{PREFIX}{item}.{value}")
}

#[must_use]
pub fn parse(port: &str) -> Option<(Uuid, &str)> {
    let (id, value) = port.strip_prefix(PREFIX)?.split_once('.')?;
    Some((Uuid::parse_str(id).ok()?, value))
}

#[must_use]
pub fn port_type(port: &str) -> Option<PortType> {
    let (_, value) = parse(port)?;
    Some(match value {
        "fill_colour" | "stroke_colour" | "gradient_colour" | "stroke_gradient_colour" => {
            PortType::Colour
        }
        _ => PortType::Number,
    })
}

pub(crate) fn relink(port: &mut String, link: impl FnOnce(&mut Uuid)) {
    let Some((mut id, value)) = parse(port).map(|(id, value)| (id, value.to_owned())) else {
        return;
    };
    link(&mut id);
    *port = self::port(id, &value);
}

fn lands(to: &InputRef) -> Option<&str> {
    match to {
        InputRef::Param {
            node: NodeRef::Source,
            port,
        } if port.starts_with(PREFIX) => Some(port),
        _ => None,
    }
}

#[must_use]
pub fn drives(layer: &Layer) -> bool {
    matches!(layer.kind, LayerKind::Shape { .. })
        && layer.switches.fx
        && layer.graph.edges.iter().any(|e| lands(&e.to).is_some())
}

macro_rules! slots {
    ($slot:ident, $find:ident, $of_item:ident, $of_modifier:ident, $as:ident, $get:ident $(, $m:tt)?) => {
        enum $slot<'a> {
            Number(&'a $($m)? Property),
            Colour(&'a $($m)? [Property; 4]),
        }

        fn $find<'a>(entries: &'a $($m)? [ShapeEntry], id: Uuid, value: &str) -> Option<$slot<'a>> {
            for entry in entries {
                match entry {
                    ShapeEntry::Item(item) if item.id == id => return $of_item(item, value),
                    ShapeEntry::Modifier(m) if m.id == id => {
                        return $of_modifier(m, value).map($slot::Number)
                    }
                    ShapeEntry::Group(group) => {
                        if let Some(found) = $find(&$($m)? group.entries, id, value) {
                            return Some(found);
                        }
                    }
                    _ => {}
                }
            }
            None
        }

        fn $of_item<'a>(i: &'a $($m)? ShapeItem, value: &str) -> Option<$slot<'a>> {
            let colour = match value {
                "fill_colour" => Some(i.fill.$as()),
                "stroke_colour" => Some(i.stroke.$as()),
                "gradient_colour" => Some(i.gradient_colour.$as()),
                "stroke_gradient_colour" => {
                    return i.stroke_gradient.$as()?.colour.$as().map($slot::Colour)
                }
                _ => None,
            };
            if let Some(found) = colour {
                return found.map($slot::Colour);
            }
            Some($slot::Number(match value {
                "stroke_width" => &$($m)? i.stroke_width,
                "opacity" => &$($m)? i.opacity,
                "dash" => i.dashes.$get(0)?,
                "gap" => i.dashes.$get(1)?,
                "dash_offset" => &$($m)? i.dash_offset,
                "gradient_start_x" => &$($m)? i.gradient_start_x,
                "gradient_start_y" => &$($m)? i.gradient_start_y,
                "gradient_end_x" => &$($m)? i.gradient_end_x,
                "gradient_end_y" => &$($m)? i.gradient_end_y,
                "gradient_start_opacity" => &$($m)? i.gradient_start_opacity,
                "gradient_end_opacity" => &$($m)? i.gradient_end_opacity,
                "gradient_start_position" => &$($m)? i.gradient_start_position,
                "gradient_end_position" => &$($m)? i.gradient_end_position,
                "gradient_highlight" => &$($m)? i.gradient_highlight,
                "gradient_highlight_angle" => &$($m)? i.gradient_highlight_angle,
                "stroke_gradient_start_x" => &$($m)? i.stroke_gradient.$as()?.start_x,
                "stroke_gradient_start_y" => &$($m)? i.stroke_gradient.$as()?.start_y,
                "stroke_gradient_end_x" => &$($m)? i.stroke_gradient.$as()?.end_x,
                "stroke_gradient_end_y" => &$($m)? i.stroke_gradient.$as()?.end_y,
                "stroke_gradient_start_opacity" => &$($m)? i.stroke_gradient.$as()?.start_opacity,
                "stroke_gradient_end_opacity" => &$($m)? i.stroke_gradient.$as()?.end_opacity,
                "stroke_gradient_start_position" => &$($m)? i.stroke_gradient.$as()?.start_position,
                "stroke_gradient_end_position" => &$($m)? i.stroke_gradient.$as()?.end_position,
                "stroke_gradient_highlight" => &$($m)? i.stroke_gradient.$as()?.highlight,
                "stroke_gradient_highlight_angle" => {
                    &$($m)? i.stroke_gradient.$as()?.highlight_angle
                }
                "taper_start" => &$($m)? i.taper.$as()?.start,
                "taper_end" => &$($m)? i.taper.$as()?.end,
                "taper_start_length" => &$($m)? i.taper.$as()?.start_length,
                "taper_end_length" => &$($m)? i.taper.$as()?.end_length,
                "taper_ease" => &$($m)? i.taper.$as()?.ease,
                "cap_roundness" => &$($m)? i.stroke_ends.$as()?.cap_roundness,
                "mitre_limit" => &$($m)? i.stroke_ends.$as()?.mitre_limit,
                "shape_width" => &$($m)? i.primitive.$as()?.width,
                "shape_height" => &$($m)? i.primitive.$as()?.height,
                "shape_position_x" => &$($m)? i.primitive.$as()?.position_x,
                "shape_position_y" => &$($m)? i.primitive.$as()?.position_y,
                "shape_rotation" => &$($m)? i.primitive.$as()?.rotation,
                "roundness" => &$($m)? i.primitive.$as()?.roundness,
                "points" => &$($m)? i.primitive.$as()?.points,
                "outer_radius" => &$($m)? i.primitive.$as()?.outer_radius,
                "inner_radius" => &$($m)? i.primitive.$as()?.inner_radius,
                "outer_roundness" => &$($m)? i.primitive.$as()?.outer_roundness,
                "inner_roundness" => &$($m)? i.primitive.$as()?.inner_roundness,
                _ => return None,
            }))
        }

        fn $of_modifier<'a>(m: &'a $($m)? ShapeModifier, value: &str) -> Option<&'a $($m)? Property> {
            Some(match (&$($m)? m.kind, value) {
                (ModifierKind::Repeat(r), "repeat_copies") => &$($m)? r.copies,
                (ModifierKind::Repeat(r), "repeat_offset") => &$($m)? r.offset,
                (ModifierKind::Repeat(r), "repeat_anchor_x") => &$($m)? r.anchor_x,
                (ModifierKind::Repeat(r), "repeat_anchor_y") => &$($m)? r.anchor_y,
                (ModifierKind::Repeat(r), "repeat_position_x") => &$($m)? r.position_x,
                (ModifierKind::Repeat(r), "repeat_position_y") => &$($m)? r.position_y,
                (ModifierKind::Repeat(r), "repeat_rotation") => &$($m)? r.rotation,
                (ModifierKind::Repeat(r), "repeat_scale") => &$($m)? r.scale,
                (ModifierKind::Repeat(r), "repeat_start_opacity") => &$($m)? r.start_opacity,
                (ModifierKind::Repeat(r), "repeat_end_opacity") => &$($m)? r.end_opacity,
                (ModifierKind::Trim(t), "trim_start") => &$($m)? t.start,
                (ModifierKind::Trim(t), "trim_end") => &$($m)? t.end,
                (ModifierKind::Trim(t), "trim_offset") => &$($m)? t.offset,
                (ModifierKind::Offset(o), "offset_path") => &$($m)? o.amount,
                (ModifierKind::Twist(t), "twist_angle") => &$($m)? t.angle,
                (ModifierKind::Twist(t), "twist_rotation") => &$($m)? t.rotation,
                (ModifierKind::Twist(t), "twist_axis") => &$($m)? t.axis,
                (ModifierKind::Twist(t), "twist_centre_x") => &$($m)? t.centre_x,
                (ModifierKind::Twist(t), "twist_centre_y") => &$($m)? t.centre_y,
                (ModifierKind::Deform(d), "deform_amount") => &$($m)? d.amount,
                (ModifierKind::Deform(d), "deform_scale") => &$($m)? d.scale,
                (ModifierKind::Deform(d), "deform_evolution") => &$($m)? d.evolution,
                (ModifierKind::Deform(d), "deform_seed") => &$($m)? d.seed,
                (ModifierKind::Deform(d), "deform_detail") => &$($m)? d.detail,
                (ModifierKind::Smooth(s), "smooth_amount") => &$($m)? s.amount,
                (ModifierKind::Morph(m), "morph_mix") => &$($m)? m.mix,
                (ModifierKind::Morph(m), "morph_offset") => &$($m)? m.offset,
                _ => return None,
            })
        }
    };
}

slots!(Seen, seen, seen_item, seen_modifier, as_ref, get);
slots!(Slot, slot, slot_item, slot_modifier, as_mut, get_mut, mut);

fn limits(value: &str) -> (f64, f64) {
    let percent = ["opacity", "start_position", "end_position"]
        .iter()
        .any(|end| value.ends_with(end))
        || value.starts_with("taper_");
    match value {
        _ if percent => (0.0, 100.0),
        "trim_start" | "trim_end" | "morph_mix" | "cap_roundness" => (0.0, 100.0),
        "stroke_width" | "dash" | "gap" | "shape_width" | "shape_height" | "outer_radius"
        | "inner_radius" | "smooth_amount" => (0.0, f64::INFINITY),
        _ => (f64::NEG_INFINITY, f64::INFINITY),
    }
}

fn first_amount(value: &str, base: f64) -> f64 {
    match (limits(value), value) {
        ((low, high), _) if high.is_finite() => reach(base, low, high),
        (_, "points" | "repeat_copies") => 3.0,
        (_, "stroke_width") => 10.0,
        (_, "repeat_scale" | "twist_angle") => 20.0,
        _ if value.ends_with("rotation") || value.ends_with("angle") => 36.0,
        _ => (base.abs() * 0.5).max(20.0),
    }
}

fn contents(layer: &Layer) -> Option<&[ShapeEntry]> {
    match &layer.kind {
        LayerKind::Shape { contents } => Some(contents),
        _ => None,
    }
}

fn named(entries: &[ShapeEntry], id: Uuid) -> Option<&str> {
    entries.iter().find_map(|entry| match entry {
        ShapeEntry::Item(i) => (i.id == id).then_some(i.name.as_str()),
        ShapeEntry::Modifier(m) => (m.id == id).then_some(m.name.as_str()),
        ShapeEntry::Group(g) => named(&g.entries, id),
    })
}

#[must_use]
pub fn name_of<'a>(layer: &'a Layer, port: &str) -> Option<&'a str> {
    named(contents(layer)?, parse(port)?.0)
}

pub(crate) fn prune(layer: &mut Layer) -> Option<LayerGraph> {
    let LayerKind::Shape { contents } = &layer.kind else {
        return None;
    };
    let gone = |e: &Edge| {
        let shape = lands(&e.to).and_then(parse);
        shape.is_some_and(|(id, _)| named(contents, id).is_none())
    };
    let graph = &mut layer.graph;
    let fed = graph.edges.iter().filter(|e| gone(e));
    let idle: Vec<Uuid> = fed
        .filter_map(|e| match &e.from {
            OutputRef::Driver { node, .. } => Some(*node),
            _ => None,
        })
        .collect();
    if idle.is_empty() {
        return None;
    }
    let before = graph.clone();
    graph.edges.retain(|e| !gone(e));
    super::live::forget(graph, idle);
    Some(before)
}

pub(super) fn own(
    layer: &Layer,
    port: &str,
    t: f64,
    context: &Arc<ExpressionContext>,
) -> Option<Value> {
    let (id, value) = parse(port)?;
    let read = |p: &Property| p.value_at_with_context(t, Arc::clone(context));
    Some(match seen(contents(layer)?, id, value)? {
        Seen::Number(p) => Value::Float(read(p) as f32),
        Seen::Colour(c) => {
            let mut now = c.each_ref().map(read);
            crate::oklab::mix_keys(c, &mut now, t, context.document.colour_mixing, &read);
            Value::Colour(now.map(|v| v as f32))
        }
    })
}

pub fn react(
    comp: &Composition,
    layer: &Layer,
    ports: &[&str],
    ask: Ask,
) -> Result<LayerGraph, ReactionError> {
    let entries = contents(layer).ok_or(ReactionError::NoControl)?;
    let mut rows = Vec::new();
    for port in ports {
        let (id, value) = parse(port).ok_or(ReactionError::NoControl)?;
        match seen(entries, id, value).ok_or(ReactionError::NoControl)? {
            Seen::Colour(c) if ports.len() == 1 => {
                let own = c.each_ref().map(|p| p.value_at(ask.at));
                return colours::react(&layer.graph, NodeRef::Source, (port, own), ask);
            }
            Seen::Colour(_) => return Err(ReactionError::NoControl),
            Seen::Number(p) => {
                let base = p.value_at(ask.at);
                rows.push(Row {
                    port: (*port).to_owned(),
                    base,
                    amount: first_amount(value, base),
                    own: true,
                });
            }
        }
    }
    wire(comp.frame_rate.fps(), &layer.graph, SUBJECT, rows, ask)
}

fn put(entries: &mut [ShapeEntry], port: &str, to: Value) {
    let Some((id, value)) = parse(port) else {
        return;
    };
    match (slot(entries, id, value), to) {
        (Some(Slot::Number(p)), Value::Float(v)) if v.is_finite() => {
            let (low, high) = limits(value);
            *p = Property::fixed(f64::from(v).clamp(low, high));
        }
        (Some(Slot::Colour(c)), Value::Colour(to)) => {
            for (p, v) in c.iter_mut().zip(to).take(3) {
                *p = Property::fixed(f64::from(v));
            }
        }
        _ => {}
    }
}

#[must_use]
pub fn moved<'a>(
    doc: &Arc<Document>,
    comp: &'a Composition,
    t: f64,
    audio: &dyn AudioTap,
) -> Cow<'a, Composition> {
    let clocks = GroupClocks::new(comp);
    let mut next = Cow::Borrowed(comp);
    for (at, layer) in comp.layers.iter().enumerate() {
        if !drives(layer) || !clocks.in_span(layer, t) {
            continue;
        }
        let lt = clocks.local_time(layer, t);
        let context = Arc::new(ExpressionContext {
            document: Arc::clone(doc),
            comp: Some(comp.id),
            layer: Some(layer.id),
            comp_time: clocks.comp_time(layer.id, t),
            current_depth: 0,
            inputs: None,
        });
        let values = driven_source_values(&layer.graph, lt, Arc::clone(&context), Some(audio));
        let corner = {
            let _on = OnLayer::at(context, lt);
            contents(layer).and_then(|c| contents_bounds(c, 0.0))
        };
        let Some(own) = next.to_mut().layers.get_mut(at) else {
            continue;
        };
        if let LayerKind::Shape { contents } = &mut own.kind {
            for (port, value) in values {
                put(contents, &port, value);
            }
        }
        if let Some((x, y, ..)) = corner {
            own.extra
                .insert(CORNER.to_owned(), serde_json::json!([x, y]));
        }
    }
    next
}

pub(crate) fn corner(layer: &Layer) -> Option<(f64, f64)> {
    let told = layer.extra.get(CORNER)?.as_array()?;
    Some((told.first()?.as_f64()?, told.get(1)?.as_f64()?))
}

#[cfg(test)]
mod tests;
