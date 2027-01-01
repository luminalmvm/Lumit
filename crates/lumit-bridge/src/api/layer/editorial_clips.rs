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
        lumit_core::sequence::edit::row_ops(comp, layer, clips, start_offset).map_err(|why| {
            match why {
                lumit_core::sequence::edit::EditError::Time(_) => BridgeError::InvalidTime,
                _ => BridgeError::NotSequence,
            }
        })
    }

    #[frb(ignore)]
    pub(super) fn detach_layer_audio(&self) -> Result<LayerReference, BridgeError> {
        use lumit_core::model::LayerKind;
        use lumit_core::ops::Op;

        let doc = self.document()?;
        let comp = doc.comp(self.comp_id).ok_or(BridgeError::InvalidComp)?;
        let (_, source) = comp
            .layers
            .iter()
            .enumerate()
            .find(|(_, layer)| layer.id == self.layer_id)
            .ok_or(BridgeError::InvalidLayer)?;
        if source.audio_only
            || !lumit_render::headless::AudioJobsBuilder::new().layer_has_audio(&doc, source)
        {
            return Err(BridgeError::NoAudio);
        }

        let projected = crate::editorial_placement::layer(source)?;
        let picture = projected.as_ref().unwrap_or(source);
        let LayerKind::Sequence { clips } = &picture.kind else {
            return Err(BridgeError::NoAudio);
        };
        let mut clips = clips.clone();
        let sounds = clips
            .iter_mut()
            .filter(|clip| clip.audible)
            .map(lumit_core::sequence::Clip::detach_audio)
            .collect::<Vec<_>>();
        let name = lumit_core::edits::layers::track_name(
            comp.layers.iter().map(|l| l.name.as_str()),
            true,
        );
        let mut sound = lumit_core::edits::layers::copy_audio(picture, name);
        sound.kind = LayerKind::Sequence {
            clips: sounds.into(),
        };
        let new_id = sound.id;
        let mut ops = self.clip_ops_in(&doc, clips.into_vec(), picture.start_offset)?;
        ops.push(
            lumit_core::group::order::GroupOrder::add_below(&comp, self.layer_id, sound)
                .map_err(BridgeError::OpError)?,
        );
        ops.push(Op::SetLayerAudible {
            comp: self.comp_id,
            layer: self.layer_id,
            audible: false,
        });
        self.commit(Op::Batch { ops })?;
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
    let reach = clip.source_reach(source.span);
    let exact = |t: lumit_core::time::Rational| {
        (layer.start_offset.0.to_f64() + t.to_f64()) * f64::from(comp.frame_rate.num())
            / f64::from(comp.frame_rate.den())
    };
    let name = |source: lumit_core::sequence::ClipSource| {
        doc.item(source.id())
            .map(|i| i.name().to_string())
            .unwrap_or_default()
    };
    let stack = clip.control_stack();
    let (keys, pending) = clip.strip_keys(doc, &stack);
    let times = |keys: Vec<lumit_core::time::Rational>| {
        (!keys.is_empty()).then(|| keys.into_iter().map(rational_of).collect())
    };
    BridgeClip {
        id: clip.id,
        reactions: super::reactions::reacting_clip(clip),
        key_times: times(keys),
        component_link: clip.component_link(),
        source_map: clip.retime.as_ref().map(|map| BridgeSourceMap {
            pending_keys: times(pending),
            clock: ClipClock {
                clip: clip.clone(),
                rate: comp.frame_rate,
                offset: layer.start_offset.0,
            },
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
        controls_loaded: controls || (layer.audio_only && clip.effects.is_empty()),
        effects: stack
            .iter()
            .map(|e| {
                let full = controls
                    || clip_transform::is_intrinsic(e)
                    || e.effect.match_name == lumit_core::fx::effects::stabilise::MATCH_NAME;
                let instance = if full {
                    crate::api::effect::with_live_inputs(e, doc)
                } else {
                    std::borrow::Cow::Borrowed(e)
                };
                let mut info = crate::api::effect::read::instance(
                    &instance,
                    lumit_core::time::Rational::ZERO,
                    false,
                    full,
                );
                if full {
                    info.derived_params
                        .extend(crate::api::effect::read::clip_frames(e));
                }
                info
            })
            .collect(),
        fx: clip.fx,
        gain_db: clip.gain_level(),
        gain: BridgeScalar::read_at(&clip.gain_db, crate::api::clip_gain::clip_zero(layer, clip)),
        source_name: doc
            .comp(clip.source.id())
            .and_then(lumit_core::captions::titles::source)
            .map_or_else(
                || source.name.to_owned(),
                |(_, text)| text.text.replace('\n', " "),
            ),
        every_frame_speed: source.every_frame_speed(comp.frame_rate),
        opacity: crate::api::cut::attributes::picture_level(doc, layer, clip),
        takes: match clip.takes.is_empty() {
            true => Vec::new(),
            false => std::iter::once(clip.source)
                .chain(clip.takes.iter().map(|t| t.source))
                .map(name)
                .collect(),
        },
        transition_in: clip.edges[0].as_ref().map(|e| e.effect.match_name.clone()),
        transition_out: clip.edges[1].as_ref().map(|e| e.effect.match_name.clone()),
        transition: clip
            .transition
            .as_ref()
            .map(|t| t.effect.match_name.clone()),
        link: clip.link,
        audible: clip.audible,
        source_in: rational_of(clip.source_in),
        source_out: rational_of(clip.source_out),
        source_is_comp: matches!(clip.source, lumit_core::sequence::ClipSource::Comp(_)),
        solid: match clip.source {
            lumit_core::sequence::ClipSource::Solid(id) => {
                doc.solid(id).map(crate::api::assets::BridgeSolidDef::read)
            }
            _ => None,
        },
        placement_transform: clip_transform::placement(doc, comp, layer, clip, source, controls),
        source_is_adjustment: clip.source == lumit_core::sequence::ClipSource::Adjustment,
        transform_effect: clip.placement.as_ref().map(|_| clip.id),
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
                .and_then(lumit_core::sequence::ownership::artwork_layer)
                .map(|content| content.label),
            lumit_core::sequence::ClipSource::Solid(def) => {
                Some(lumit_core::model::LayerKind::Solid { def }.default_label())
            }
            lumit_core::sequence::ClipSource::Adjustment => Some(
                clip.adjustment_coverage
                    .and_then(|source| doc.comp(source))
                    .and_then(lumit_core::sequence::ownership::artwork_layer)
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
    rate: lumit_core::time::FrameRate,
    offset: lumit_core::time::Rational,
}

#[frb(opaque)]
pub struct SourceKeySearch {
    scan: lumit_core::sequence::clock::scan::KeyScan,
}

impl SourceKeySearch {
    pub fn read_page(&mut self) -> Result<(Vec<BridgeSourceVisit>, u64, u64), BridgeError> {
        let page = self.scan.advance(256).ok_or(BridgeError::InvalidTime)?;
        Ok((
            page.visits.into_iter().map(Into::into).collect(),
            page.completed,
            page.total,
        ))
    }
}

impl ClipClock {
    #[frb(sync)]
    pub fn search_keys(&self, times: Vec<BridgeRational>) -> Result<SourceKeySearch, BridgeError> {
        let keys = times
            .into_iter()
            .map(comp_time)
            .collect::<Result<Vec<_>, _>>()?;
        let scan = lumit_core::sequence::clock::scan::KeyScan::new(
            self.clip.clone(),
            keys,
            self.rate,
            self.offset,
        )
        .ok_or(BridgeError::InvalidTime)?;
        Ok(SourceKeySearch { scan })
    }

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
        lumit_core::planes::seed_clip_frames(&mut instance);
        lumit_core::fx::builtins::point_self_layer_params_at(&mut instance, self.layer_id);
        self.seed_extract_channels(Some(clip), &mut instance);
        Ok(instance)
    }
}

impl From<lumit_core::sequence::FadeShape> for BridgeClipFadeShape {
    fn from(shape: lumit_core::sequence::FadeShape) -> Self {
        use lumit_core::sequence::FadeShape as S;
        match shape {
            S::Linear => BridgeClipFadeShape::Linear,
            S::Fast => BridgeClipFadeShape::Fast,
            S::Slow => BridgeClipFadeShape::Slow,
            S::Smooth => BridgeClipFadeShape::Smooth,
            S::Sharp => BridgeClipFadeShape::Sharp,
            S::Custom { x1, y1, x2, y2 } => BridgeClipFadeShape::Custom { x1, y1, x2, y2 },
        }
    }
}

impl From<BridgeClipFadeShape> for lumit_core::sequence::FadeShape {
    fn from(shape: BridgeClipFadeShape) -> Self {
        use lumit_core::sequence::FadeShape as S;
        match shape {
            BridgeClipFadeShape::Linear => S::Linear,
            BridgeClipFadeShape::Fast => S::Fast,
            BridgeClipFadeShape::Slow => S::Slow,
            BridgeClipFadeShape::Smooth => S::Smooth,
            BridgeClipFadeShape::Sharp => S::Sharp,
            // Through the constructor, so a handle dragged past its bound
            // arrives inside the box rather than as a curve the engine would
            // have to guard against later.
            BridgeClipFadeShape::Custom { x1, y1, x2, y2 } => S::custom(x1, y1, x2, y2),
        }
    }
}

impl From<lumit_core::sequence::Fade> for BridgeClipFade {
    fn from(fade: lumit_core::sequence::Fade) -> Self {
        BridgeClipFade {
            seconds: fade.seconds.to_f64(),
            shape: fade.shape.into(),
        }
    }
}

impl TryFrom<BridgeClipFade> for lumit_core::sequence::Fade {
    type Error = BridgeError;

    fn try_from(fade: BridgeClipFade) -> Result<Self, BridgeError> {
        // On the millisecond grid, which is finer than any fade a person drags
        // and exact enough that the handle lands where the readout says. A
        // negative or unrepresentable length is refused rather than clamped:
        // it can only come from a caller bug.
        if !(fade.seconds.is_finite() && fade.seconds >= 0.0) {
            return Err(BridgeError::InvalidTime);
        }
        Ok(lumit_core::sequence::Fade {
            seconds: lumit_core::time::Rational::from_f64_on_grid(fade.seconds, 1000)
                .map_err(|_| BridgeError::InvalidTime)?,
            shape: fade.shape.into(),
        })
    }
}
