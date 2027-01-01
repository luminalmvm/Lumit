use std::borrow::Cow;

use uuid::Uuid;

use crate::anim::{Animation, Property};

use super::{Clip, ClipData, ClipSource, Fade, Shown};
use crate::model::{Layer, LayerKind};
use crate::retime::Interpolation;
use crate::time::Rational;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SourceSpan {
    Open,
    Finite(Rational),
    #[default]
    Unknown,
}

impl SourceSpan {
    pub fn composition(comp: &crate::model::Composition) -> Self {
        if super::ownership::is_artwork(comp) {
            Self::Open
        } else {
            Self::Finite(comp.duration.0)
        }
    }

    pub fn duration(self) -> Option<Rational> {
        match self {
            Self::Finite(length) => Some(length),
            Self::Open | Self::Unknown => None,
        }
    }

    pub fn covers(self, first: Rational, last: Rational) -> bool {
        self == Self::Open
            || (!first.is_negative() && self.duration().is_none_or(|end| last <= end))
    }

    pub fn room(self, clip: &Clip, at_start: bool) -> Option<Rational> {
        if self == Self::Open {
            return None;
        }
        clip.spare(at_start, self.duration())
    }

    pub fn permits_trim(self, clip: &Clip, start_delta: Rational, end_delta: Rational) -> bool {
        let fits = |at_start, by| self.room(clip, at_start).is_none_or(|room| by <= room);
        (!start_delta.is_negative() || start_delta.checked_neg().is_ok_and(|by| fits(true, by)))
            && (end_delta <= Rational::ZERO || fits(false, end_delta))
    }
}

impl Layer {
    pub fn single_footage(&self) -> Option<Uuid> {
        match &self.kind {
            LayerKind::Footage { item } => Some(*item),
            LayerKind::Sequence { clips } => match clips.as_slice() {
                [clip] => match clip.source {
                    ClipSource::Footage(id) => Some(id),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        }
    }
}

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
        Clip::from(ClipData {
            id,
            source,
            adjustment_coverage: None,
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
            placement: None,
            masks: Vec::new(),
            paint: Vec::new(),
            puppet: None,
            graph: None,
            inputs: None,
            grade_versions: None,
            fx: true,
            gain_db: super::clip_gain::unity(),
            link: None,
            linked_by_user: false,
            audio_streams: crate::model::AudioStreams::default(),
            audible: matches!(source, ClipSource::Footage(_) | ClipSource::Comp(_)),
            blend: None,
            label: None,
            group: None,
            opacity: 1.0,
            takes: Vec::new(),
            edges: Default::default(),
            transition: None,
            extra: serde_json::Map::new(),
        })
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
        Shown::One { clip, gain } if gain == 1.0 && collapses(layer, clip) => Some(clip),
        _ => None,
    }
}

pub(crate) fn collapses(layer: &Layer, clip: &Clip) -> bool {
    clip.placement.is_none()
        && clip.masks.is_empty()
        && clip.paint.is_empty()
        && clip.puppet.is_none()
        && clip.angle.is_none()
        && clip.opacity == 1.0
        && clip.blend.is_none()
        && !clip
            .picture_effects(layer.switches.fx)
            .any(|effect| effect.enabled)
        && clip.grade_versions.is_none()
        && !matches!(clip.interpolation, crate::retime::Interpolation::Flow(_))
        && matches!(clip.source, ClipSource::Comp(_))
}

pub fn drawn_kind(layer: &Layer, lt: f64) -> Cow<'_, LayerKind> {
    match collapsed(layer, lt).map(|clip| clip.source) {
        Some(ClipSource::Comp(comp)) => Cow::Owned(LayerKind::Precomp { comp }),
        _ => Cow::Borrowed(&layer.kind),
    }
}

const COMPOSITION_CLOCK: &str = "composition_source_clock";

pub fn layer_sound_map(property: &Property, offset: Rational) -> Property {
    let mut map = property.clone();
    if map.animation.has_expression() {
        map.extra.insert(
            COMPOSITION_CLOCK.into(),
            serde_json::json!([Rational::ZERO, offset]),
        );
    }
    map
}

pub fn uses_source_clock(map: &Property) -> bool {
    map.extra.contains_key(COMPOSITION_CLOCK)
}

pub fn start_clock(map: &mut Property, parent: Rational) {
    let clock = serde_json::json!([Rational::ZERO, parent]);
    map.extra.insert(COMPOSITION_CLOCK.into(), clock);
}

pub fn source_clock(map: &Property) -> Option<(Rational, Rational)> {
    serde_json::from_value(map.extra.get(COMPOSITION_CLOCK)?.clone()).ok()
}

pub fn mapped_time(map: &Property, time: f64) -> f64 {
    if map.animation.has_expression() {
        if let Some((local, parent)) = source_clock(map) {
            let local = match map.animation {
                Animation::Expression(_) => local,
                _ => Rational::ZERO,
            };
            let mut context = crate::expression::ExpressionContext::detached();
            context.comp_time = time + parent.to_f64();
            return map.value_at_with_context(time + local.to_f64(), std::sync::Arc::new(context));
        }
    }
    map.value_at(time)
}

pub fn layer_clip_id(layer: Uuid) -> Uuid {
    Uuid::from_u128(layer.as_u128() ^ (0xfu128 << 76))
}

fn shift_map(map: &mut Property, delta: Rational) -> Option<()> {
    if matches!(map.animation, Animation::Expression(_)) {
        return Some(());
    }
    crate::preset::shift_property(map, delta)
}

pub fn from_layer(layer: &Layer) -> Result<Option<Clip>, crate::time::TimeError> {
    if layer.is_adjustment() {
        return Ok(None);
    }
    let source = match layer.kind {
        LayerKind::Precomp { comp } => ClipSource::Comp(comp),
        LayerKind::Footage { item } => ClipSource::Footage(item),
        LayerKind::Solid { def } => ClipSource::Solid(def),
        _ => return Ok(None),
    };
    let duration = layer.out_point.delta(layer.in_point)?.0;
    if duration <= Rational::ZERO {
        return Ok(None);
    }
    let start = layer.in_point.delta(layer.start_offset)?.0;
    let end = start.checked_add(duration)?;
    let id = layer_clip_id(layer.id);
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
        shift_map(&mut map, shift).ok_or(crate::time::TimeError::Overflow)?;
        map.extra.insert(
            COMPOSITION_CLOCK.into(),
            serde_json::json!([start, layer.in_point.0]),
        );
        clip.source_in = source_on_grid(&map, Rational::ZERO)?;
        clip.source_out = source_on_grid(&map, duration)?;
        clip.retime = Some(map);
    }
    Ok(Some(clip))
}

pub fn native_timing(
    layer: &Layer,
    clip: &Clip,
    offset: Rational,
) -> Result<Option<Layer>, crate::time::TimeError> {
    use crate::time::CompTime;
    let start = offset.checked_add(clip.place_start)?;
    let end = start.checked_add(clip.place_duration)?;
    let local = clip
        .retime
        .as_ref()
        .and_then(source_clock)
        .map_or(clip.source_in, |(local, _)| local);
    let mut next = layer.clone();
    next.in_point = CompTime(start);
    next.out_point = CompTime(end);
    next.start_offset = CompTime(start.checked_sub(local)?);
    next.retime = clip
        .retime
        .clone()
        .map(|map| layer_map(map, local))
        .transpose()?;
    let Some(mut check) = from_layer(&next)? else {
        return Ok(None);
    };
    check.place_start = clip.place_start;
    if let (Some(proposed), Some(projected)) = (&clip.retime, &mut check.retime) {
        if !matches!(proposed.animation, Animation::Expression(_)) {
            match proposed.extra.get(COMPOSITION_CLOCK) {
                Some(clock) => {
                    projected
                        .extra
                        .insert(COMPOSITION_CLOCK.into(), clock.clone());
                }
                None => {
                    projected.extra.remove(COMPOSITION_CLOCK);
                }
            }
        }
    }
    Ok((check == *clip).then_some(next))
}

pub fn as_sequence(native: &Layer) -> Result<Option<Layer>, crate::time::TimeError> {
    let Some(clip) = from_layer(native)? else {
        return Ok(None);
    };
    let mut row = native.clone();
    row.kind = LayerKind::Sequence {
        clips: vec![clip].into(),
    };
    row.audio_streams = Default::default();
    row.graph_inputs = None;
    row.retime = None;
    Ok(Some(row))
}

pub(super) fn rebase_map(map: &Property, by: Rational) -> Option<Property> {
    let (local, parent) = source_clock(map)?;
    let mut result = map.clone();
    shift_map(&mut result, Rational::ZERO.checked_sub(by).ok()?)?;
    result.extra.insert(
        COMPOSITION_CLOCK.into(),
        serde_json::json!([local.checked_add(by).ok()?, parent.checked_add(by).ok()?]),
    );
    Some(result)
}

pub fn source_on_grid(map: &Property, at: Rational) -> Result<Rational, crate::time::TimeError> {
    Rational::from_f64_on_grid(mapped_time(map, at.to_f64()), Rational::FLICK_DEN)
}

pub fn set_retime_map(clip: &mut Clip, mut map: Property) -> Result<(), crate::time::TimeError> {
    if !uses_source_clock(&map)
        && matches!(
            &map.animation,
            Animation::Expression(_) | Animation::Keyframed(_) | Animation::Layered(_)
        )
    {
        let turns = match &map.animation {
            Animation::Keyframed(keys) => keys
                .windows(2)
                .filter_map(|pair| pair[1].value.partial_cmp(&pair[0].value))
                .filter(|order| !order.is_eq())
                .try_fold(None, |last, dir| {
                    if last.is_some_and(|prev| prev != dir) {
                        None
                    } else {
                        Some(Some(dir))
                    }
                })
                .is_none(),
            _ => true,
        };
        if turns {
            map.extra.insert(
                COMPOSITION_CLOCK.into(),
                serde_json::json!([Rational::ZERO, clip.place_start]),
            );
        }
    }
    if uses_source_clock(&map) {
        clip.source_in = source_on_grid(&map, Rational::ZERO)?;
        clip.source_out = source_on_grid(&map, clip.place_duration)?;
    } else if let Animation::Keyframed(keys) = &map.animation {
        if let (Some(first), Some(last)) = (keys.first(), keys.last()) {
            if (first.value - clip.source_in.to_f64()).abs() >= 1e-9 {
                clip.source_in = Rational::from_f64_on_grid(first.value, Rational::FLICK_DEN)?;
            }
            clip.source_out = Rational::from_f64_on_grid(last.value, Rational::FLICK_DEN)?;
        }
    }
    clip.retime = Some(map);
    Ok(())
}

pub(super) fn extend_mapped(
    clip: &Clip,
    map: &Property,
    duration: Rational,
    by: Rational,
) -> Option<Clip> {
    let retime = rebase_map(map, by)?;
    Some(Clip::from(ClipData {
        place_start: clip.place_start.checked_add(by).ok()?,
        place_duration: duration,
        source_in: source_on_grid(&retime, Rational::ZERO).ok()?,
        source_out: source_on_grid(&retime, duration).ok()?,
        retime: Some(retime),
        ..(**clip).clone()
    }))
}

pub fn layer_map(
    mut property: Property,
    start: Rational,
) -> Result<Property, crate::time::TimeError> {
    property.extra.remove(COMPOSITION_CLOCK);
    shift_map(&mut property, start).ok_or(crate::time::TimeError::Overflow)?;
    Ok(property)
}
