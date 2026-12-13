use std::borrow::Cow;

use uuid::Uuid;

use crate::anim::{Animation, Property};

use super::{Clip, ClipSource, Fade, Shown};
use crate::model::{Layer, LayerKind};
use crate::retime::Interpolation;
use crate::time::Rational;

impl Clip {
    pub fn new(
        source: ClipSource,
        source_in: Rational,
        source_out: Rational,
        place_start: Rational,
        place_duration: Rational,
    ) -> Self {
        Self::with_id(
            Uuid::now_v7(),
            source,
            source_in,
            source_out,
            place_start,
            place_duration,
        )
    }

    fn with_id(
        id: Uuid,
        source: ClipSource,
        source_in: Rational,
        source_out: Rational,
        place_start: Rational,
        place_duration: Rational,
    ) -> Self {
        Self {
            id,
            source,
            angle: None,
            source_in,
            source_out,
            place_start,
            place_duration,
            retime: None,
            interpolation: Interpolation::default(),
            fade_in: Fade::default(),
            fade_out: Fade::default(),
            effects: Vec::new(),
            inputs: None,
            grade_versions: None,
            fx: true,
            gain_db: 0.0,
            link: None,
            audio_streams: crate::model::AudioStreams::default(),
            audible: true,
            blend: None,
            label: None,
            group: None,
            opacity: 1.0,
            takes: Vec::new(),
            transition: None,
            extra: serde_json::Map::new(),
        }
    }
}

pub fn collapsed(layer: &Layer, lt: f64) -> Option<&Clip> {
    if !layer.switches.collapse {
        return None;
    }
    let LayerKind::Sequence { clips } = &layer.kind else {
        return None;
    };
    match super::shown_at(clips, lt) {
        Shown::One { clip, gain }
            if gain == 1.0
                && clip.angle.is_none()
                && clip.opacity == 1.0
                && clip.blend.is_none()
                && (!clip.fx || !clip.effects.iter().any(|effect| effect.enabled))
                && clip.grade_versions.is_none()
                && !matches!(clip.interpolation, crate::retime::Interpolation::Flow(_))
                && matches!(clip.source, ClipSource::Comp(_)) =>
        {
            Some(clip)
        }
        _ => None,
    }
}

pub fn drawn_kind(layer: &Layer, lt: f64) -> Cow<'_, LayerKind> {
    match collapsed(layer, lt).map(|clip| clip.source) {
        Some(ClipSource::Comp(comp)) => Cow::Owned(LayerKind::Precomp { comp }),
        _ => Cow::Borrowed(&layer.kind),
    }
}

const COMPOSITION_CLOCK: &str = "composition_source_clock";

pub(super) fn composition_bounded(map: &Property) -> bool {
    map.extra.contains_key(COMPOSITION_CLOCK)
}

pub(super) fn mapped_time(map: &Property, time: f64) -> f64 {
    if matches!(map.animation, Animation::Expression(_)) {
        if let Some((local, parent)) = map
            .extra
            .get(COMPOSITION_CLOCK)
            .and_then(|v| serde_json::from_value::<(Rational, Rational)>(v.clone()).ok())
        {
            let mut context = crate::expression::ExpressionContext::detached();
            context.comp_time = time + parent.to_f64();
            return map.value_at_with_context(time + local.to_f64(), std::sync::Arc::new(context));
        }
    }
    map.value_at(time)
}

pub fn from_layer(layer: &Layer) -> Result<Option<Clip>, crate::time::TimeError> {
    if layer.is_adjustment() {
        return Ok(None);
    }
    let source = match layer.kind {
        LayerKind::Precomp { comp } => ClipSource::Comp(comp),
        LayerKind::Footage { item } if layer.retime.is_none() => ClipSource::Footage(item),
        LayerKind::Solid { def } if layer.retime.is_none() => ClipSource::Solid(def),
        _ => return Ok(None),
    };
    let duration = layer.out_point.delta(layer.in_point)?.0;
    if duration <= Rational::ZERO {
        return Ok(None);
    }
    let start = layer.in_point.delta(layer.start_offset)?.0;
    let end = start.checked_add(duration)?;
    let id = Uuid::from_u128(layer.id.as_u128() ^ (0xfu128 << 76));
    let mut clip = Clip::with_id(id, source, start, end, start, duration);
    clip.interpolation = layer.interpolation.clone();
    clip.audio_streams = layer.audio_streams.clone();
    clip.inputs.clone_from(&layer.graph_inputs);
    let shift = Rational::ZERO.checked_sub(start)?;
    if let Some(inputs) = &mut clip.inputs {
        crate::preset::shift_keys(std::slice::from_mut(inputs), shift);
    }
    if let Some(map) = &layer.retime {
        let mut map = map.clone();
        if let Animation::Keyframed(keys) = &mut map.animation {
            for key in keys {
                key.time = key.time.checked_add(shift)?;
            }
        }
        map.extra.insert(
            COMPOSITION_CLOCK.into(),
            serde_json::json!([start, layer.in_point.0]),
        );
        let source = |t: Rational| {
            Rational::from_f64_on_grid(mapped_time(&map, t.to_f64()), Rational::FLICK_DEN)
        };
        clip.source_in = source(Rational::ZERO)?;
        clip.source_out = source(duration)?;
        clip.retime = Some(map);
    }
    Ok(Some(clip))
}

pub fn as_sequence(native: &Layer) -> Result<Option<Layer>, crate::time::TimeError> {
    let Some(clip) = from_layer(native)? else {
        return Ok(None);
    };
    let mut row = native.clone();
    row.kind = LayerKind::Sequence { clips: vec![clip] };
    row.audio_streams = Default::default();
    row.graph_inputs = None;
    row.retime = None;
    Ok(Some(row))
}
