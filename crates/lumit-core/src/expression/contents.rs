use crate::anim::Property;
use crate::model::{Layer, LayerKind};
use crate::retime::Interpolation;
use crate::shape::modifier::{ModifierKind, ShapeEntry};
use crate::shape::{GradientStop, ShapeItem};

pub(super) fn properties(layer: &Layer) -> impl Iterator<Item = &Property> {
    let mut out: Vec<&Property> = vec![&layer.volume_db, &layer.pan];
    out.extend(layer.transform.own_colour.iter());
    out.extend(layer.audio_routes.sends.iter().map(|send| &send.level_db));
    if let Interpolation::Flow(flow) = &layer.interpolation {
        out.push(&flow.input_fps);
    }
    for m in &layer.masks {
        out.extend([&m.opacity, &m.feather, &m.expansion]);
        out.extend(&m.vertex_feather);
    }
    for s in &layer.paint {
        out.extend([&s.start, &s.end]);
    }
    for p in layer.puppet.iter().flat_map(|p| &p.pins) {
        out.extend([&p.x, &p.y, &p.rotation, &p.scale, &p.amount]);
    }
    match &layer.kind {
        LayerKind::Text { document } => out.extend(
            document
                .animators
                .iter()
                .flat_map(crate::preset_parts::animator_values),
        ),
        LayerKind::Shape { contents, .. } => entries(contents, &mut out),
        LayerKind::Sequence { clips, .. } => out.extend(clips.iter().map(|clip| &clip.gain_db)),
        _ => {}
    }
    out.into_iter()
}

fn entries<'a>(contents: &'a [ShapeEntry], out: &mut Vec<&'a Property>) {
    for entry in contents {
        match entry {
            ShapeEntry::Group(group) => entries(&group.entries, out),
            ShapeEntry::Item(item) => self::item(item, out),
            ShapeEntry::Modifier(modifier) => match &modifier.kind {
                ModifierKind::Repeat(r) => out.extend([
                    &r.copies,
                    &r.offset,
                    &r.anchor_x,
                    &r.anchor_y,
                    &r.position_x,
                    &r.position_y,
                    &r.rotation,
                    &r.scale,
                    &r.start_opacity,
                    &r.end_opacity,
                ]),
                ModifierKind::Trim(t) => out.extend([&t.start, &t.end, &t.offset]),
                ModifierKind::Offset(o) => out.push(&o.amount),
                ModifierKind::Twist(t) => {
                    out.extend([&t.angle, &t.rotation, &t.axis, &t.centre_x, &t.centre_y]);
                }
                ModifierKind::Deform(d) => {
                    out.extend([&d.amount, &d.scale, &d.evolution, &d.seed, &d.detail]);
                }
                ModifierKind::Smooth(s) => out.push(&s.amount),
                ModifierKind::Morph(m) => out.extend([&m.mix, &m.offset]),
            },
        }
    }
}

fn item<'a>(i: &'a ShapeItem, out: &mut Vec<&'a Property>) {
    out.extend(i.fill.iter().flatten());
    out.extend(i.stroke.iter().flatten());
    out.extend([&i.stroke_width, &i.opacity, &i.dash_offset]);
    out.extend(&i.dashes);
    out.extend(i.gradient_colour.iter().flatten());
    out.extend([
        &i.gradient_start_x,
        &i.gradient_start_y,
        &i.gradient_end_x,
        &i.gradient_end_y,
        &i.gradient_start_opacity,
        &i.gradient_end_opacity,
        &i.gradient_start_position,
        &i.gradient_end_position,
        &i.gradient_highlight,
        &i.gradient_highlight_angle,
    ]);
    stops(&i.gradient_stops, out);
    if let Some(g) = &i.stroke_gradient {
        out.extend(g.colour.iter().flatten());
        out.extend([
            &g.start_x,
            &g.start_y,
            &g.end_x,
            &g.end_y,
            &g.start_opacity,
            &g.end_opacity,
            &g.start_position,
            &g.end_position,
            &g.highlight,
            &g.highlight_angle,
        ]);
        stops(&g.stops, out);
    }
    if let Some(t) = &i.taper {
        out.extend([&t.start, &t.end, &t.start_length, &t.end_length, &t.ease]);
    }
    if let Some(e) = &i.stroke_ends {
        out.extend([&e.cap_roundness, &e.mitre_limit]);
    }
    if let Some(p) = &i.primitive {
        out.extend([
            &p.position_x,
            &p.position_y,
            &p.width,
            &p.height,
            &p.roundness,
            &p.points,
            &p.rotation,
            &p.outer_radius,
            &p.inner_radius,
            &p.outer_roundness,
            &p.inner_roundness,
        ]);
    }
}

fn stops<'a>(stops: &'a [GradientStop], out: &mut Vec<&'a Property>) {
    for s in stops {
        out.extend([&s.position, &s.opacity]);
        out.extend(&s.colour);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::cell::Cell;

    use super::{GradientStop, Property, ShapeEntry, ShapeItem};
    use crate::mask::{BezierPath, PathKeyframe};
    use crate::shape::animation::Visitor;

    impl Visitor for &Cell<usize> {
        fn property(self, _: &mut Property) -> Option<()> {
            self.set(self.get() + 1);
            Some(())
        }
        fn path_keys(self, _: &mut BezierPath, _: &mut Vec<PathKeyframe>) -> Option<()> {
            Some(())
        }
    }

    #[test]
    fn a_cut_clip_moves_every_number_a_shape_has() {
        let path = BezierPath {
            vertices: Vec::new(),
            closed: true,
        };
        let mut item = ShapeItem::filled("Card", path, crate::model::LinearColour([0.5; 4]));
        let colour = item.fill.clone();
        item.stroke = colour.clone();
        item.gradient_colour = colour.clone();
        item.dashes = vec![Property::fixed(4.0)];
        item.gradient_stops = vec![GradientStop {
            position: Property::fixed(50.0),
            colour: colour.unwrap(),
            opacity: Property::fixed(100.0),
            midpoint: 50.0,
        }];
        item.stroke_gradient = serde_json::from_str(r#"{"kind": 1}"#).unwrap();
        item.taper = serde_json::from_str("{}").unwrap();
        item.stroke_ends = Some(Box::new(crate::shape::ends::StrokeEnds::new(0, 0)));
        item.primitive = serde_json::from_str(r#"{"kind": 0}"#).unwrap();

        let mut contents = vec![ShapeEntry::Item(item)];
        let moved = Cell::new(0);
        (&moved).visit(&mut contents).unwrap();
        let mut all = Vec::new();
        super::entries(&contents, &mut all);
        assert_eq!(moved.get(), all.len());
    }
}
