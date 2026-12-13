use super::*;

impl LayerReference {
    #[frb(ignore)]
    pub(super) fn clip_in<'a>(
        &self,
        doc: &'a lumit_core::model::Document,
        id: Uuid,
    ) -> Result<std::borrow::Cow<'a, lumit_core::sequence::Clip>, BridgeError> {
        let comp = doc.comp(self.comp_id).ok_or(BridgeError::InvalidItem)?;
        let layer = comp
            .layers
            .iter()
            .find(|l| l.id == self.layer_id)
            .ok_or(BridgeError::InvalidLayer)?;
        crate::editorial_placement::find(layer, id)
    }

    #[frb(ignore)]
    pub(super) fn editorial_layer(&self) -> Result<Layer, BridgeError> {
        let native = self.item()?;
        Ok(crate::editorial_placement::layer(&native)?.unwrap_or(native))
    }

    #[frb(ignore)]
    pub(crate) fn clips_and_index(
        &self,
        clip: Uuid,
    ) -> Result<(Vec<lumit_core::sequence::Clip>, usize), BridgeError> {
        let layer = self.editorial_layer()?;
        let lumit_core::model::LayerKind::Sequence { clips } = layer.kind else {
            return Err(BridgeError::NotSequence);
        };
        let index = clips
            .iter()
            .position(|c| c.id == clip)
            .ok_or(BridgeError::InvalidLayer)?;
        Ok((clips.into_vec(), index))
    }

    #[frb(ignore)]
    pub(crate) fn clip_ops(
        &self,
        clips: Vec<lumit_core::sequence::Clip>,
        start_offset: lumit_core::time::CompTime,
    ) -> Result<Vec<lumit_core::ops::Op>, BridgeError> {
        self.clip_ops_in(self.document()?.as_ref(), clips, start_offset)
    }
    #[frb(ignore)]
    pub(crate) fn clip_ops_in(
        &self,
        doc: &lumit_core::model::Document,
        clips: Vec<lumit_core::sequence::Clip>,
        start_offset: lumit_core::time::CompTime,
    ) -> Result<Vec<lumit_core::ops::Op>, BridgeError> {
        let comp = doc.comp(self.comp_id).ok_or(BridgeError::InvalidItem)?;
        let layer = comp
            .layers
            .iter()
            .find(|l| l.id == self.layer_id)
            .ok_or(BridgeError::InvalidLayer)?;
        let was = (layer.in_point.0, layer.out_point.0, layer.start_offset);
        let span = lumit_core::sequence::clips_span(&clips);
        use lumit_core::model::LayerKind;
        use lumit_core::ops::Op;
        let mut ops = Vec::new();
        if !matches!(layer.kind, LayerKind::Sequence { .. }) {
            if lumit_core::sequence::placement::from_layer(layer)
                .map_err(|_| BridgeError::InvalidTime)?
                .is_none()
            {
                return Err(BridgeError::NotSequence);
            }
            if layer.audio_streams != Default::default() {
                ops.push(Op::SetLayerAudioStreams {
                    comp: comp.id,
                    layer: layer.id,
                    streams: Default::default(),
                });
            }
            if layer.retime.is_some() {
                ops.push(Op::SetRetimeProperty {
                    comp: comp.id,
                    layer: layer.id,
                    retime: None,
                });
            }
            if layer.graph_inputs.is_some() {
                ops.push(Op::SetLayerGraphInputs {
                    comp: comp.id,
                    layer: layer.id,
                    inputs: None,
                });
            }
            ops.push(Op::SetLayerKind {
                comp: comp.id,
                layer: layer.id,
                kind: Box::new(LayerKind::Sequence {
                    clips: clips.into(),
                }),
            });
        } else {
            if let LayerKind::Sequence { clips: old } = &layer.kind {
                if let Some(edit) = lumit_core::ops::sequence::Splice::between(old, clips) {
                    ops.push(Op::SpliceSequence {
                        comp: comp.id,
                        layer: layer.id,
                        edit,
                    });
                }
            }
        }
        if let Some((start, end)) = span {
            let at = |t| {
                start_offset
                    .0
                    .checked_add(t)
                    .map_err(|_| BridgeError::InvalidTime)
            };
            let (start, end) = (at(start)?, at(end)?);
            if (start, end, start_offset) != was {
                ops.push(Op::SetLayerSpan {
                    comp: comp.id,
                    layer: layer.id,
                    in_point: lumit_core::time::CompTime(start),
                    out_point: lumit_core::time::CompTime(end),
                    start_offset,
                });
            }
        }
        Ok(ops)
    }

    #[frb(ignore)]
    pub(super) fn detach_layer_audio(&self) -> Result<LayerReference, BridgeError> {
        let mut sound = self.item()?;
        if sound.audio_only {
            return Err(BridgeError::NoAudio);
        }
        let comp = self.composition()?;
        let index = comp
            .layers
            .iter()
            .position(|l| l.id == self.layer_id)
            .ok_or(BridgeError::InvalidLayer)?;

        let snapshot = {
            let proj = self.project()?;
            let proj = proj.read().map_err(|_| BridgeError::ReadFailed)?;
            proj.store.snapshot()
        };
        if !lumit_render::headless::AudioJobsBuilder::new().layer_has_audio(&snapshot, &sound) {
            return Err(BridgeError::NoAudio);
        }

        sound.id = Uuid::now_v7();
        sound.audio_only = true;
        if let lumit_core::model::LayerKind::Sequence { clips } = &mut sound.kind {
            for clip in clips {
                clip.id = Uuid::now_v7();
                clip.link = None;
                clip.group = None;
            }
        }
        let new_id = sound.id;

        self.commit(lumit_core::ops::Op::Batch {
            ops: vec![
                lumit_core::ops::Op::AddLayer {
                    comp: self.comp_id,
                    index: index + 1,
                    layer: Box::new(sound),
                },
                lumit_core::ops::Op::SetLayerAudible {
                    comp: self.comp_id,
                    layer: self.layer_id,
                    audible: false,
                },
            ],
        })?;
        Ok(LayerReference::new(self.project_id, self.comp_id, new_id))
    }
}

#[frb(ignore)]
pub(super) fn bridge_clip<'a>(
    sources: &mut Sources<'a>,
    doc: &'a lumit_core::model::Document,
    comp: &lumit_core::model::Composition,
    layer: &Layer,
    clip: &lumit_core::sequence::Clip,
    controls: bool,
) -> BridgeClip {
    use lumit_core::time::CompTime;
    let source = sources.get(doc, clip.source);
    let at = |t: lumit_core::time::Rational| {
        comp.frame_rate
            .frame_at(CompTime(layer.start_offset.0.checked_add(t).unwrap_or(t)))
    };
    let reach = clip.source_reach(source.duration);
    let exact = |t: lumit_core::time::Rational| {
        (layer.start_offset.0.to_f64() + t.to_f64()) * f64::from(comp.frame_rate.num())
            / f64::from(comp.frame_rate.den())
    };
    let name = |source: lumit_core::sequence::ClipSource| {
        doc.item(source.id())
            .map(|i| i.name().to_string())
            .unwrap_or_default()
    };
    BridgeClip {
        id: clip.id,
        component_link: clip.component_link(),
        source_map: clip.retime.as_ref().map(|map| BridgeSourceMap {
            clock: ClipClock { clip: clip.clone() },
            unclamped: lumit_core::sequence::placement::uses_source_clock(map),
            turns: clip.source_turns().into_iter().map(rational_of).collect(),
        }),
        place_start: rational_of(clip.place_start),
        place_duration: rational_of(clip.place_duration),
        start_frame: at(clip.place_start),
        end_frame: at(clip.place_end()),
        speed_percent: clip.constant_speed().map(|s| s * 100.0),
        retimed: clip.retime.is_some(),
        retime: (clip.retime.is_some() || clip.identity_end() != clip.source_out)
            .then(|| crate::editorial_placement::displayed_map(clip)),
        reach_start_frame: reach.map(|(start, _)| at(start)),
        reach_end_frame: reach.map(|(_, end)| at(end)),
        fade_in: clip.fade_in.into(),
        fade_out: clip.fade_out.into(),
        controls_loaded: controls || clip.effects.is_empty(),
        effects: clip
            .effects
            .iter()
            .map(|e| {
                crate::api::effect::read::instance(
                    e,
                    lumit_core::time::Rational::ZERO,
                    false,
                    controls || clip_transform::is_intrinsic(e),
                )
            })
            .collect(),
        fx: clip.fx,
        gain_db: clip.gain_db,
        source_name: source.name.to_owned(),
        every_frame_speed: source.every_frame_speed(comp.frame_rate),
        opacity: clip.opacity,
        takes: match clip.takes.is_empty() {
            true => Vec::new(),
            false => std::iter::once(clip.source)
                .chain(clip.takes.iter().map(|t| t.source))
                .map(name)
                .collect(),
        },
        transition: clip
            .transition
            .as_ref()
            .map(|t| t.effect.match_name.clone()),
        link: clip.link,
        audible: clip.audible,
        source_in: rational_of(clip.source_in),
        source_out: rational_of(clip.source_out),
        source_is_comp: matches!(clip.source, lumit_core::sequence::ClipSource::Comp(_)),
        solid: clip_transform::solid(doc, layer, clip),
        source_is_adjustment: clip.source == lumit_core::sequence::ClipSource::Adjustment,
        transform_effect: clip
            .effects
            .iter()
            .find(|e| clip_transform::is_intrinsic(e))
            .map(|e| e.id),
        source: clip.adjustment_coverage.unwrap_or_else(|| clip.source.id()),
        blend: clip.blend.map(|blend| {
            lumit_core::model::BlendMode::ALL
                .iter()
                .position(|b| *b == blend)
                .unwrap_or(0) as u32
        }),
        label: clip.label,
        artwork_label: match clip.source {
            lumit_core::sequence::ClipSource::Comp(source) if clip.angle.is_none() => doc
                .comp(source)
                .and_then(crate::api::cut::place::graphics::native::artwork_content)
                .map(|content| content.label),
            lumit_core::sequence::ClipSource::Solid(def) => {
                Some(lumit_core::model::LayerKind::Solid { def }.default_label())
            }
            lumit_core::sequence::ClipSource::Adjustment => Some(
                clip.adjustment_coverage
                    .and_then(|source| doc.comp(source))
                    .and_then(crate::api::cut::place::graphics::native::artwork_content)
                    .map_or_else(
                        || lumit_core::model::LayerKind::Adjustment.default_label(),
                        |coverage| coverage.label,
                    ),
            ),
            _ => None,
        },
        group: clip.group,
        start_exact: exact(clip.place_start),
        end_exact: exact(clip.place_end()),
        angle: crate::api::multicam::clip_angle(doc, clip),
        copy: crate::api::template::copy::clip_template_of(doc, clip).and_then(|comp| {
            crate::api::template::copy::bridge_copy(doc, comp, clip.inputs.as_ref())
        }),
        waveform_streams: (!clip.audio_streams.places().is_empty())
            .then(|| clip.audio_streams.places().to_vec()),
    }
}

#[frb(non_opaque)]
pub struct BridgeSourceVisit {
    pub source: BridgeRational,
    pub first: BridgeRational,
    pub last: BridgeRational,
    pub end_exclusive: bool,
    pub speed_in: f64,
    pub speed_out: f64,
}

impl From<lumit_core::sequence::clock::SourceVisit> for BridgeSourceVisit {
    fn from(visit: lumit_core::sequence::clock::SourceVisit) -> Self {
        Self {
            source: rational_of(visit.source),
            first: rational_of(visit.first),
            last: rational_of(visit.last),
            end_exclusive: visit.end_exclusive,
            speed_in: visit.speed_in,
            speed_out: visit.speed_out,
        }
    }
}

#[frb(opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct ClipClock {
    clip: lumit_core::sequence::Clip,
}

impl ClipClock {
    #[frb(sync)]
    pub fn project_keys(
        &self,
        times: Vec<BridgeRational>,
    ) -> Result<Vec<BridgeSourceVisit>, BridgeError> {
        let times = times
            .into_iter()
            .map(comp_time)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(self
            .clip
            .source_visits(&times)
            .ok_or(BridgeError::InvalidTime)?
            .into_iter()
            .map(BridgeSourceVisit::from)
            .collect())
    }

    #[frb(sync)]
    pub fn source_samples(
        &self,
        local: Vec<BridgeRational>,
    ) -> Result<Vec<BridgeSourceVisit>, BridgeError> {
        local
            .into_iter()
            .map(|time| {
                self.clip
                    .source_visit(comp_time(time)?)
                    .map(BridgeSourceVisit::from)
                    .ok_or(BridgeError::InvalidTime)
            })
            .collect()
    }

    pub fn source_window(
        &self,
        start: BridgeRational,
        end: BridgeRational,
        intervals: u32,
    ) -> Result<Vec<f64>, BridgeError> {
        let start = comp_time(start)?;
        let end = comp_time(end)?;
        if end <= start || intervals == 0 || intervals > 8192 {
            return Err(BridgeError::InvalidTime);
        }
        let offset = self.clip.place_start.to_f64() + start.to_f64();
        let step = (end.to_f64() - start.to_f64()) / f64::from(intervals);
        let mut points = Vec::with_capacity(intervals as usize + 1);
        for i in 0..=intervals {
            let time = self.clip.held_source_time(offset + f64::from(i) * step);
            if !time.is_finite() {
                return Err(BridgeError::InvalidTime);
            }
            points.push(time);
        }
        Ok(points)
    }
}

impl LayerReference {
    #[frb(ignore)]
    pub(crate) fn fresh_clip_effect(
        &self,
        clip: Uuid,
        name: &str,
    ) -> Result<lumit_core::model::EffectInstance, BridgeError> {
        if lumit_core::fx::catalogue::BUILTIN_DEFS
            .get(name)
            .is_some_and(|def| def.schema().category.is_driver())
            || name == lumit_core::fx::effects::grade_group::GRADE_GROUP
        {
            return Err(BridgeError::UnknownEffectName);
        }

        let (width, height) = self.clip_picture_size(clip)?;
        let mut instance = lumit_core::fx::builtins::instantiate_for_raster(name, width, height)
            .ok_or(BridgeError::UnknownEffectName)?;
        lumit_core::fx::builtins::point_self_layer_params_at(&mut instance, self.layer_id);
        Ok(instance)
    }
}
