use super::modifier::{ModifierKind, ShapeEntry};
use super::{GradientStop, ShapeItem};
use crate::anim::{Animation, Property};
use crate::expression::ExpressionContext;
use std::sync::Arc;

#[derive(Clone, Copy)]
pub(super) struct Sample<'a> {
    pub time: f64,
    pub context: &'a Arc<ExpressionContext>,
}

impl Visitor for Sample<'_> {
    fn property(self, p: &mut Property) -> Option<()> {
        if !matches!(p.animation, Animation::Static(_)) {
            let value = p.value_at_with_context(self.time, self.context.clone());
            if !value.is_finite() {
                return None;
            }
            *p = Property::fixed(value);
        }
        Some(())
    }
    fn path_keys(
        self,
        _: &mut crate::mask::BezierPath,
        _: &mut Vec<crate::mask::PathKeyframe>,
    ) -> Option<()> {
        Some(())
    }
}

macro_rules! properties {
    ($clock:ident, $row:ident, $($field:ident),+ $(,)?) => {
        $clock.properties([$(&mut $row.$field,)+])
    };
}

pub(crate) trait Visitor: Copy {
    fn property(self, p: &mut Property) -> Option<()>;
    fn path_keys(
        self,
        path: &mut crate::mask::BezierPath,
        keys: &mut Vec<crate::mask::PathKeyframe>,
    ) -> Option<()>;
    fn properties<'a>(self, values: impl IntoIterator<Item = &'a mut Property>) -> Option<()> {
        for p in values {
            self.property(p)?;
        }
        Some(())
    }

    fn stops(self, stops: &mut [GradientStop]) -> Option<()> {
        for stop in stops {
            self.property(&mut stop.position)?;
            self.property(&mut stop.opacity)?;
            self.properties(&mut stop.colour)?;
        }
        Some(())
    }

    fn shape(self, item: &mut ShapeItem) -> Option<()> {
        properties!(
            self,
            item,
            stroke_width,
            opacity,
            dash_offset,
            gradient_start_x,
            gradient_start_y,
            gradient_end_x,
            gradient_end_y,
            gradient_start_opacity,
            gradient_end_opacity,
            gradient_highlight,
            gradient_highlight_angle
        )?;
        self.path_keys(&mut item.path, &mut item.path_keys)?;
        self.properties(&mut item.dashes)?;
        for channels in [&mut item.fill, &mut item.stroke, &mut item.gradient_colour]
            .into_iter()
            .flatten()
        {
            self.properties(channels)?;
        }
        self.stops(&mut item.gradient_stops)?;
        if let Some(g) = &mut item.stroke_gradient {
            properties!(
                self,
                g,
                start_x,
                start_y,
                end_x,
                end_y,
                start_opacity,
                end_opacity,
                highlight,
                highlight_angle
            )?;
            if let Some(channels) = &mut g.colour {
                self.properties(channels)?;
            }
            self.stops(&mut g.stops)?;
        }
        if let Some(t) = &mut item.taper {
            properties!(self, t, start, end, start_length, end_length, ease)?;
        }
        if let Some(p) = &mut item.primitive {
            properties!(
                self,
                p,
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
                inner_roundness
            )?;
        }
        Some(())
    }

    fn visit(self, entries: &mut [ShapeEntry]) -> Option<()> {
        for entry in entries {
            match entry {
                ShapeEntry::Group(g) => self.visit(&mut g.entries)?,
                ShapeEntry::Item(item) => self.shape(item)?,
                ShapeEntry::Modifier(m) => match &mut m.kind {
                    ModifierKind::Repeat(p) => properties!(
                        self,
                        p,
                        copies,
                        offset,
                        anchor_x,
                        anchor_y,
                        position_x,
                        position_y,
                        rotation,
                        scale,
                        start_opacity,
                        end_opacity
                    )?,
                    ModifierKind::Trim(p) => properties!(self, p, start, end, offset)?,
                    ModifierKind::Offset(p) => self.property(&mut p.amount)?,
                    ModifierKind::Twist(p) => {
                        properties!(self, p, angle, rotation, axis, centre_x, centre_y)?
                    }
                    ModifierKind::Deform(p) => {
                        properties!(self, p, amount, scale, evolution, seed, detail)?
                    }
                    ModifierKind::Smooth(p) => self.property(&mut p.amount)?,
                    ModifierKind::Morph(p) => properties!(self, p, mix, offset)?,
                },
            }
        }
        Some(())
    }
}
