use super::Clock;
use crate::anim::{remapped, Property};
use crate::model::TextDocument;
use crate::shape::modifier::{ModifierKind, ShapeEntry};
use crate::shape::{GradientStop, ShapeItem};

macro_rules! properties {
    ($clock:ident, $row:ident, $($field:ident),+ $(,)?) => {
        $clock.properties([$(&mut $row.$field,)+])
    };
}

impl Clock {
    fn properties<'a>(self, values: impl IntoIterator<Item = &'a mut Property>) -> Option<()> {
        for p in values {
            self.property(p)?;
        }
        Some(())
    }

    pub(super) fn paths(self, keys: &mut [crate::mask::PathKeyframe]) -> Option<()> {
        for key in keys {
            key.time = self.duration(key.time)?;
        }
        Some(())
    }

    pub(super) fn text(self, document: &mut TextDocument) -> Option<()> {
        if document.expression.is_some() {
            return None;
        }
        self.property(&mut document.path_offset)?;
        if let Some(keys) = &mut document.keys {
            self.property(&mut keys.index)?;
        }
        if let Some(number) = &mut document.number {
            self.property(&mut number.value)?;
        }
        if let Some(captions) = &mut document.captions {
            let captions = std::sync::Arc::make_mut(captions);
            for cue in &mut captions.cues {
                if captions.source.is_some() && cue.item.is_some() {
                    continue;
                }
                cue.start = self.duration(cue.start)?;
                cue.end = self.duration(cue.end)?;
                for word in &mut cue.words {
                    word.start = self.duration(word.start)?;
                    word.end = self.duration(word.end)?;
                }
            }
        }
        let scale = self.scale.to_f64();
        for a in &mut document.animators {
            self.properties(crate::preset_parts::animator_rows(a))?;
            a.follow_offset *= scale;
            for s in std::iter::once(&mut a.selector).chain(&mut a.selectors) {
                s.delay.animation = remapped(&s.delay.animation, scale, 0.0)?;
                for p in [&mut s.wiggles, &mut s.bounce_frequency, &mut s.bounce_decay] {
                    p.animation = remapped(&p.animation, scale.recip(), 0.0)?;
                }
            }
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
        self.paths(&mut item.path_keys)?;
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

    pub(super) fn shapes(self, entries: &mut [ShapeEntry]) -> Option<()> {
        for entry in entries {
            match entry {
                ShapeEntry::Group(g) => self.shapes(&mut g.entries)?,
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
