use super::*;
use lumit_core::anim::SideInterp;
use lumit_core::model::{Composition, LayerKind};
use lumit_core::ops::Op;
use lumit_core::time::{Duration, FrameRate, SourceTime};

impl LayerReference {
    #[frb(sync)]
    pub fn get_retime_property(&self) -> Result<Option<BridgeScalar>, BridgeError> {
        let layer = self.item()?;
        Ok(layer
            .retime
            .as_ref()
            .map(|r| BridgeScalar::read_at(r, layer.start_offset.0)))
    }

    #[frb(sync)]
    pub fn toggle_retime_property(&self) -> Result<bool, BridgeError> {
        let layer = self.item()?;
        let on = layer.retime.is_none();
        self.commit(self.toggle_op(&layer, on)?)?;
        Ok(on)
    }

    #[frb(ignore)]
    pub(crate) fn toggle_op(&self, layer: &Layer, on: bool) -> Result<Op, BridgeError> {
        if matches!(layer.kind, LayerKind::Sequence { .. }) {
            return Err(BridgeError::NotRetimeable);
        }
        let retime = if on {
            Some(Self::identity(layer)?)
        } else {
            None
        };
        let change = Op::SetRetimeProperty {
            comp: self.comp_id,
            layer: self.layer_id,
            retime,
        };
        Ok(if on {
            change
        } else {
            self.unretime_op(layer, change)
        })
    }

    #[frb(ignore)]
    fn identity(layer: &Layer) -> Result<Property, BridgeError> {
        let local = |t: CompTime| {
            t.delta(layer.start_offset)
                .map(|d| d.0)
                .map_err(|_| BridgeError::InvalidTime)
        };
        Ok(Layer::identity_retime(
            local(layer.in_point)?,
            local(layer.out_point)?,
        ))
    }

    #[frb(ignore)]
    pub(crate) fn unretime_op(
        &self,
        layer: &Layer,
        removal: lumit_core::ops::Op,
    ) -> lumit_core::ops::Op {
        let Some((in_point, out_point, start_offset)) = self.reanchored_span(layer) else {
            return removal;
        };
        let mut ops = vec![removal];
        ops.extend(self.keys_held(layer.start_offset, start_offset));
        ops.push(Op::SetLayerSpan {
            comp: self.comp_id,
            layer: self.layer_id,
            in_point,
            out_point,
            start_offset,
        });
        Op::Batch { ops }
    }

    #[frb(ignore)]
    fn keys_held(&self, was: CompTime, now: CompTime) -> Option<Op> {
        let by = was.0.checked_sub(now.0).ok()?;
        (!by.is_zero()).then_some(Op::MoveLayerKeys {
            comp: self.comp_id,
            layer: self.layer_id,
            by,
        })
    }

    #[frb(ignore)]
    fn reanchored_span(&self, layer: &Layer) -> Option<(CompTime, CompTime, CompTime)> {
        let rate = self.composition().ok()?.frame_rate;

        let local = layer.in_point.0.checked_sub(layer.start_offset.0).ok()?;
        let seconds = layer.source_time_at(local.to_f64());
        let approximate = CompTime(Rational::from_f64_on_grid(seconds, Rational::FLICK_DEN).ok()?);
        let anchor = SourceTime(rate.time_of_frame(rate.frame_at(approximate)).ok()?.0);
        lumit_core::ops::unretimed_span(
            layer.in_point,
            layer.out_point,
            anchor,
            self.source_length(layer),
        )
    }

    #[frb(ignore)]
    pub(crate) fn source_size(&self, layer: &Layer) -> Option<(u32, u32)> {
        use crate::api::template::copy::picture_size;
        use lumit_core::model::LayerKind;
        use lumit_core::sequence::ClipSource;
        let doc = self.document().ok()?;
        let comp = doc.comp(self.comp_id)?;
        let size = |item| picture_size(self.project_id, &doc, comp, item).ok();
        let (w, h) = match &layer.kind {
            LayerKind::Footage { item } => size(*item)?,
            LayerKind::Sequence { clips } => clips
                .iter()
                .filter_map(|clip| match clip.source {
                    ClipSource::Footage(item) | ClipSource::Comp(item) => size(item),
                    ClipSource::Solid(def) => doc.solid(def).map(|s| (s.width, s.height)),
                    ClipSource::Adjustment => Some((comp.width, comp.height)),
                })
                .reduce(|a, b| (a.0.max(b.0), a.1.max(b.1)))?,
            LayerKind::Text { .. } => lumit_text::seed::seed_size(&doc, comp, layer),
            _ => return None,
        };
        (w > 0 && h > 0).then_some((w, h))
    }

    #[frb(ignore)]
    pub(crate) fn source_length(&self, layer: &Layer) -> Option<Duration> {
        use lumit_core::sequence::ClipSource;
        let source = match layer.kind {
            LayerKind::Precomp { comp } => ClipSource::Comp(comp),
            LayerKind::Footage { item } => ClipSource::Footage(item),
            _ => return None,
        };
        let project = self.project().ok()?;
        crate::editorial_placement::sources::edit_span(&project, None, source)
            .ok()?
            .duration()
            .map(Duration)
    }

    #[frb(sync)]
    pub fn set_retime_property(&self, value: BridgeScalar) -> Result<(), BridgeError> {
        let layer = self.item()?;
        if layer.retime.is_none() {
            return Err(BridgeError::NotRetimed);
        }
        self.commit(self.map_op(&layer, &value)?)
    }

    #[frb(ignore)]
    pub(crate) fn map_op(&self, layer: &Layer, value: &BridgeScalar) -> Result<Op, BridgeError> {
        if matches!(layer.kind, LayerKind::Sequence { .. }) {
            return Err(BridgeError::NotRetimeable);
        }
        let animation = value.animation_at(layer.start_offset.0)?;
        if matches!(animation, Animation::Static(_)) {
            return self.toggle_op(layer, false);
        }
        let mut map = match &layer.retime {
            Some(map) => map.clone(),
            None => Self::identity(layer)?,
        };
        value.put(&mut map, animation, layer.start_offset.0);
        Ok(Op::SetRetimeProperty {
            comp: self.comp_id,
            layer: self.layer_id,
            retime: Some(map),
        })
    }

    #[frb(ignore)]
    fn editable_map(layer: &Layer) -> Result<Property, BridgeError> {
        match &layer.retime {
            Some(p) if matches!(p.animation, Animation::Keyframed(ref k) if k.len()>1) => {
                Ok(p.clone())
            }
            Some(_) => Err(BridgeError::NotRetimed),
            None => Self::identity(layer),
        }
    }

    #[frb(sync)]
    pub fn stretch(&self, speed_percent: f64) -> Result<(), BridgeError> {
        self.edit_layer(BridgeLayerEdit::Stretch { speed_percent })?;
        Ok(())
    }

    #[frb(ignore)]
    pub(crate) fn stretch_op(
        &self,
        layer: &Layer,
        rate: FrameRate,
        speed_percent: f64,
    ) -> Result<Op, BridgeError> {
        if !speed_percent.is_finite() || speed_percent <= 0.0 {
            return Err(BridgeError::InvalidTime);
        }

        let bad = |_| BridgeError::InvalidTime;
        let span = layer
            .out_point
            .0
            .checked_sub(layer.in_point.0)
            .map_err(bad)?;
        let frames = span.to_f64() * 100.0 / speed_percent * rate.fps();
        let whole = (rate.time_of_frame((frames.round() as i64).max(1)))
            .and_then(|length| length.0.checked_div(span))
            .map_err(bad)?;
        if (frames - frames.round()).abs() < 1e-3 {
            return self.stretch_by(layer, whole, Rational::ZERO);
        }
        Rational::from_f64_on_grid(speed_percent, 1000)
            .and_then(|percent| Rational::new(100, 1)?.checked_div(percent))
            .map_err(bad)
            .and_then(|k| self.stretch_by(layer, k, Rational::ZERO))
            .or_else(|_| self.stretch_by(layer, whole, Rational::ZERO))
    }

    #[frb(sync)]
    pub fn stretch_to(
        &self,
        in_point: BridgeRational,
        out_point: BridgeRational,
    ) -> Result<(), BridgeError> {
        let layer = self.item()?;
        let bad = |_| BridgeError::InvalidTime;
        let from = comp_time(in_point)?;
        let shift = from.checked_sub(layer.in_point.0).map_err(bad)?;
        let k = comp_time(out_point)?
            .checked_sub(from)
            .and_then(|want| {
                layer
                    .out_point
                    .0
                    .checked_sub(layer.in_point.0)
                    .and_then(|span| want.checked_div(span))
            })
            .map_err(bad)?;
        if k <= Rational::ZERO {
            return Err(BridgeError::InvalidTime);
        }
        self.commit(self.stretch_by(&layer, k, shift)?)
    }

    fn stretch_by(&self, layer: &Layer, k: Rational, shift: Rational) -> Result<Op, BridgeError> {
        if matches!(layer.kind, lumit_core::model::LayerKind::Sequence { .. }) {
            return Err(BridgeError::NotRetimeable);
        }
        let bad = |_| BridgeError::InvalidTime;
        let in_local = layer
            .in_point
            .0
            .checked_sub(layer.start_offset.0)
            .map_err(bad)?;
        let out_local = layer
            .out_point
            .0
            .checked_sub(layer.start_offset.0)
            .map_err(bad)?;
        let stretched = out_local
            .checked_sub(in_local)
            .and_then(|span| span.checked_mul(k))
            .and_then(|span| in_local.checked_add(span))
            .map_err(bad)?;
        let slid = |t: Rational| t.checked_add(shift).map(CompTime).map_err(bad);
        let start_offset = slid(layer.start_offset.0)?;
        let out_point = CompTime(start_offset.0.checked_add(stretched).map_err(bad)?);

        let map = match &layer.retime {
            Some(p) if matches!(p.animation, Animation::Layered(_)) => p.clone(),
            _ => Self::editable_map(layer)?,
        };
        let scaled = map
            .animation
            .stretched(in_local, k)
            .ok_or(BridgeError::InvalidTime)?;
        let mut map = map;
        lumit_core::reactions::retime::stretch(&mut map, (in_local, k), || {
            Self::identity(layer).ok()
        });

        Ok(Op::Batch {
            ops: vec![
                lumit_core::ops::Op::SetLayerSpan {
                    comp: self.comp_id,
                    layer: self.layer_id,
                    in_point: slid(layer.in_point.0)?,
                    out_point,
                    start_offset,
                },
                lumit_core::ops::Op::SetRetimeProperty {
                    comp: self.comp_id,
                    layer: self.layer_id,
                    retime: Some(Property {
                        animation: scaled,
                        extra: map.extra,
                    }),
                },
            ],
        })
    }

    #[frb(sync)]
    pub fn freeze_at_playhead(&self, frame: i64, hold_frames: i64) -> Result<(), BridgeError> {
        self.edit_layer(BridgeLayerEdit::Freeze { frame, hold_frames })?;
        Ok(())
    }

    #[frb(ignore)]
    pub(crate) fn freeze_op(
        &self,
        comp: &Composition,
        layer: &Layer,
        frame: i64,
        hold_frames: i64,
    ) -> Result<Op, BridgeError> {
        if matches!(layer.kind, LayerKind::Sequence { .. }) {
            return Err(BridgeError::NotRetimeable);
        }
        let bad = |_| BridgeError::InvalidTime;
        if hold_frames < 1 {
            return Err(BridgeError::InvalidTime);
        }
        let rate = comp.frame_rate;
        let frame = lumit_core::group::retime::shown_frame(comp, layer.id, frame);
        let at = rate.time_of_frame(frame).map_err(bad)?;
        let local = |t: CompTime| t.0.checked_sub(layer.start_offset.0).map_err(bad);
        let (in_local, out_local, at_local) =
            (local(layer.in_point)?, local(layer.out_point)?, local(at)?);
        if at_local <= in_local || at_local >= out_local {
            return Err(BridgeError::InvalidTime);
        }
        let hold: Rational = rate.time_of_frame(hold_frames).map_err(bad)?.0;
        let resume = at_local.checked_add(hold).map_err(bad)?;

        let mut map = Self::editable_map(layer)?;

        map.cut_preserving_shape(at_local);
        let Animation::Keyframed(keys) = &mut map.animation else {
            return Err(BridgeError::NotRetimed);
        };
        let split = at_local.to_f64();
        let Some(i) = keys
            .iter()
            .position(|k| (k.time.to_f64() - split).abs() < 1e-12)
        else {
            return Err(BridgeError::InvalidTime);
        };

        let resumes = keys[i].interp_out;
        let held = keys[i].value;
        keys[i].interp_out = SideInterp::Hold;
        for key in keys.iter_mut().skip(i + 1) {
            key.time = key.time.checked_add(hold).map_err(bad)?;
        }
        keys.insert(
            i + 1,
            Keyframe {
                time: resume,
                value: held,
                interp_in: SideInterp::Hold,
                interp_out: resumes,
            },
        );

        if keys.last().is_some_and(|k| k.time > out_local) {
            map.cut_preserving_shape(out_local);
            if let Animation::Keyframed(keys) = &mut map.animation {
                keys.retain(|k| k.time <= out_local);
            }
        }

        Ok(Op::SetRetimeProperty {
            comp: self.comp_id(),
            layer: self.id(),
            retime: Some(map),
        })
    }
}
