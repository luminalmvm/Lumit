use super::super::*;
use lumit_core::anim::Property;
use lumit_core::model::{LinearColour, TransformGroup};
use lumit_core::shape::{modifier::ShapeEntry, primitive::ShapePrimitive, ShapeItem};

pub(crate) mod native;

#[frb(non_opaque)]
#[derive(Clone)]
pub struct BridgeGraphicPlacement {
    pub layer: LayerReference,
    pub clip: Uuid,
}

fn rectangle(comp: &Composition, name: &str) -> Layer {
    let (w, h) = (f64::from(comp.width) * 0.5, f64::from(comp.height) * 0.2);
    let zero = Property::zero;
    let primitive = ShapePrimitive {
        kind: 0,
        width: Property::fixed(w),
        height: Property::fixed(h),
        position_x: zero(),
        position_y: zero(),
        roundness: zero(),
        points: Property::fixed(5.0),
        rotation: zero(),
        outer_radius: zero(),
        inner_radius: zero(),
        outer_roundness: zero(),
        inner_roundness: zero(),
        extra: Default::default(),
    };
    let mut item = ShapeItem::filled(name, primitive.path_at(0.0), LinearColour([1.0; 4]));
    item.primitive = Some(primitive);
    crate::edits::base_layer(
        name.into(),
        LayerKind::Shape {
            contents: vec![ShapeEntry::Item(item)],
        },
        comp.duration.0,
        TransformGroup {
            position_x: Property::fixed(f64::from(comp.width) * 0.5 - w * 0.5),
            position_y: Property::fixed(f64::from(comp.height) * 0.5 - h * 0.5),
            ..Default::default()
        },
    )
}

impl Edit<'_> {
    fn artwork_span(
        &self,
        span: &native::BridgeArtworkSpan,
        default_length: Option<Rational>,
    ) -> Cut<(Rational, Rational)> {
        if self.comp.graph.is_some() {
            return Err(BridgeError::InvalidComp.into());
        }
        let at = self.time(span.start_frame.max(0))?;
        let end = match (span.end_frame, default_length) {
            (Some(frame), _) => self.time(frame)?,
            (None, Some(duration)) => at.checked_add(duration)?,
            (None, None) => {
                let end = at.checked_add(Rational::new(5, 1)?)?;
                self.time(self.comp.frame_rate.nearest_frame_at(CompTime(end)))?
            }
        };
        if end <= at {
            return Err(BridgeError::InvalidTime.into());
        }
        Ok((at, end))
    }

    pub(in crate::api::cut) fn overlay_row(
        &mut self,
        target: Option<Uuid>,
        at: Rational,
        end: Rational,
    ) -> Cut<(usize, Rational, Rational)> {
        if end <= at {
            return Err(BridgeError::InvalidTime.into());
        }
        let target_index = match target {
            Some(id) => self
                .comp
                .layers
                .iter()
                .position(|l| l.id == id)
                .ok_or(BridgeError::InvalidLayer)?,
            None => 0,
        };
        let target_index = if self
            .comp
            .layers
            .get(target_index)
            .is_some_and(|l| l.audio_only)
        {
            self.comp
                .layers
                .iter()
                .position(|l| !l.audio_only)
                .unwrap_or(0)
        } else {
            target_index
        };
        let clocks = GroupClocks::new(&self.comp);
        let vacant = |r: usize| {
            let row = &self.rows[r];
            if row.audio_only || row.locked {
                return None;
            }
            let a = self.on_clock(&clocks, None, row.id, at).ok()?;
            let b = self.on_clock(&clocks, None, row.id, end).ok()?;
            let (start, finish) = (a.min(b), a.max(b));
            (start < finish && !row.clips.iter().any(|c| covers(c, start, finish)))
                .then_some((r, start, finish))
        };
        if let Some(row) = target.and_then(|id| self.row_of(id)).and_then(vacant) {
            return Ok(row);
        }
        let available = self
            .comp
            .layers
            .iter()
            .take(target_index.saturating_add(1))
            .rev()
            .filter(|layer| {
                layer.switches.visible && !layer.is_adjustment() && layer.matte.is_none()
            })
            .filter_map(|l| self.row_of(l.id))
            .find_map(vacant);
        if let Some(r) = available {
            return Ok(r);
        }
        let (width, height) = (self.comp.width, self.comp.height);
        let r = self.add_row(None, false, f64::from(width), f64::from(height));
        self.rows[r].at = target_index;
        Ok((r, at, end))
    }
}

impl CompositionReference {
    #[frb(sync)]
    pub fn cut_insert_template(
        &self,
        template: Uuid,
        span: native::BridgeArtworkSpan,
    ) -> Result<BridgeGraphicPlacement, BridgeError> {
        let mut made = None;
        let result = cut(self, |mut edit| {
            let doc = edit.base.as_ref().ok_or(BridgeError::InvalidComp)?;
            let inner = doc
                .comp(template)
                .filter(|c| c.is_template())
                .ok_or(BridgeError::InvalidComp)?;
            let fixed = inner
                .template_timing()
                .is_none()
                .then_some(inner.duration.0);
            let (at, end) = edit.artwork_span(&span, fixed)?;
            let (r, at, end) = edit.overlay_row(span.target, at, end)?;
            let length = end.checked_sub(at)?;
            let source = fixed.unwrap_or(length);
            let mut clip = Clip::new(
                ClipSource::Comp(template),
                Rational::ZERO,
                source,
                at,
                source,
            );
            if source != length {
                clip = clip.stretched(at, end).ok_or(BridgeError::InvalidTime)?;
            }
            made = Some(BridgeGraphicPlacement {
                layer: LayerReference::new(self.project_id(), self.id(), edit.rows[r].id),
                clip: clip.id,
            });
            edit.place_components(template, Some(r), vec![clip])?;
            edit.commit()
        })?;
        match result {
            BridgeCutResult::Done => made.ok_or(BridgeError::InvalidLayer),
            BridgeCutResult::NestingLoop => {
                Err(BridgeError::OpError(lumit_core::ops::OpError::NestingLoop))
            }
            _ => Err(BridgeError::InvalidLayer),
        }
    }
}
