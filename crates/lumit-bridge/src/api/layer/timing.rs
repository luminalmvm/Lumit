use super::*;
use lumit_core::anim::SideInterp;
use lumit_core::model::LayerKind;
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
        lumit_core::ops::Op::Batch {
            ops: vec![
                removal,
                lumit_core::ops::Op::SetLayerSpan {
                    comp: self.comp_id,
                    layer: self.layer_id,
                    in_point,
                    out_point,
                    start_offset,
                },
            ],
        }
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
    pub(crate) fn source_length(&self, layer: &Layer) -> Option<Duration> {
        let proj = self.project().ok()?;
        let proj = proj.read().ok()?;
        let doc = proj.store.snapshot();
        match layer.kind {
            lumit_core::model::LayerKind::Precomp { comp } => match doc.item(comp) {
                Some(lumit_core::model::ProjectItem::Composition(inner)) => Some(inner.duration),
                _ => None,
            },
            #[cfg(feature = "media")]
            lumit_core::model::LayerKind::Footage { item, .. } => {
                let Some(lumit_core::model::ProjectItem::Footage(footage)) = doc.item(item) else {
                    return None;
                };
                let src = crate::api::footage::FootageReference::resolve_source(&proj, footage)?;
                drop(proj);
                let info = crate::probe::ensure_probed(&src)?;

                Some(Duration(
                    Rational::from_f64_on_grid(info.duration_seconds, 1000).ok()?,
                ))
            }
            _ => None,
        }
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
    pub(crate) fn stretch_op(&self, layer: &Layer, speed_percent: f64) -> Result<Op, BridgeError> {
        if !speed_percent.is_finite() || speed_percent <= 0.0 {
            return Err(BridgeError::InvalidTime);
        }

        let k = Rational::from_f64_on_grid(100.0 / speed_percent, Rational::FLICK_DEN)
            .map_err(|_| BridgeError::InvalidTime)?;
        self.stretch_by(layer, k, Rational::ZERO)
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

        let map = Self::editable_map(layer)?;
        let Animation::Keyframed(keys) = &map.animation else {
            return Err(BridgeError::NotRetimed);
        };
        let scaled =
            lumit_core::retime::stretch_keys(keys, in_local, k).ok_or(BridgeError::InvalidTime)?;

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
                        animation: Animation::Keyframed(scaled),
                        extra: map.extra.clone(),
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
        layer: &Layer,
        rate: FrameRate,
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

        map.insert_key_preserving_shape(at_local);
        let Animation::Keyframed(keys) = &mut map.animation else {
            return Err(BridgeError::NotRetimed);
        };
        let Some(i) = keys.iter().position(|k| k.time == at_local) else {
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
            map.insert_key_preserving_shape(out_local);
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
