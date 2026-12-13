pub(crate) mod sources;

use std::borrow::Cow;

use lumit_core::anim::Animation;
use lumit_core::captions::CaptionsEdit;
use lumit_core::model::{Composition, Document, Layer, LayerKind, ProjectItem};
use lumit_core::ops::Op;
use lumit_core::sequence::{placement, Clip};
use lumit_core::time::Rational;
use uuid::Uuid;

use crate::api::effect::BridgeScalar;
use crate::api::BridgeError;

pub(crate) fn layer(native: &Layer) -> Result<Option<Layer>, BridgeError> {
    lumit_core::sequence::placement::as_sequence(native).map_err(|_| BridgeError::InvalidTime)
}

pub(crate) fn composition_has_audio(
    doc: &Document,
    host: &Composition,
    source: &Composition,
) -> bool {
    let precomp = crate::edits::precomp_layer(doc, host, source);
    lumit_render::headless::AudioJobsBuilder::new().layer_has_audio(doc, &precomp)
}

pub(crate) fn separate_precomp_sound(
    doc: &Document,
    mut picture: Layer,
    audio_name: String,
) -> Result<(Layer, Option<Layer>), BridgeError> {
    if !lumit_render::headless::AudioJobsBuilder::new().layer_has_audio(doc, &picture) {
        return Ok((picture, None));
    }
    let sound = lumit_core::edits::layers::split_precomp_sound(&mut picture, audio_name)
        .map_err(BridgeError::OpError)?;
    Ok((picture, Some(sound)))
}

pub(crate) fn separate_precomposed_sound(
    doc: &Document,
    outer: &Composition,
    picture_id: Uuid,
    ops: &mut Vec<Op>,
) -> Result<(), BridgeError> {
    let mut audio = lumit_render::headless::AudioJobsBuilder::new();
    let has_sound = ops.iter().any(|op| match op {
        Op::AddItem { item, .. } => match item.as_ref() {
            ProjectItem::Composition(inner) => inner
                .layers
                .iter()
                .any(|layer| audio.layer_has_audio(doc, layer)),
            _ => false,
        },
        _ => false,
    });
    if !has_sound {
        return Ok(());
    }
    let track_name = lumit_core::edits::layers::track_name(
        outer.layers.iter().map(|layer| layer.name.as_str()),
        true,
    );
    let mut addition = None;
    for op in ops.iter_mut() {
        let Op::AddLayer { index, layer, .. } = op else {
            continue;
        };
        if layer.id == picture_id && !layer.is_adjustment() {
            let sound = lumit_core::edits::layers::split_precomp_sound(layer, track_name)
                .map_err(BridgeError::OpError)?;
            addition = Some((*index + 1, sound));
            break;
        }
    }
    if let Some((index, sound)) = addition {
        for op in ops.iter_mut() {
            if let Op::EditCaptions { edit, .. } = op {
                if let CaptionsEdit::Set(Some(captions)) = edit.as_mut() {
                    if captions.source == Some(picture_id) {
                        std::sync::Arc::make_mut(captions).source = Some(sound.id);
                    }
                }
            }
        }
        ops.push(Op::AddLayer {
            comp: outer.id,
            index,
            layer: Box::new(sound),
        });
    }
    Ok(())
}

pub(crate) fn displayed_map(clip: &Clip) -> BridgeScalar {
    let map = clip.effective_retime();
    let offset = if matches!(map.animation, Animation::Expression(_)) {
        placement::source_clock(&map).and_then(|(local, _)| Rational::ZERO.checked_sub(local).ok())
    } else {
        None
    };
    BridgeScalar::read_at(&map, offset.unwrap_or(Rational::ZERO))
}

pub(crate) fn edit_retime(clip: &mut Clip, value: BridgeScalar) -> Result<(), BridgeError> {
    let mut map = clip.effective_retime();
    let next = value.animation_at(Rational::ZERO)?;
    let mut offset = Rational::ZERO;
    if matches!(next, Animation::Expression(_)) {
        if let Some((local, _)) = placement::source_clock(&map) {
            offset = Rational::ZERO
                .checked_sub(local)
                .map_err(|_| BridgeError::InvalidTime)?;
            if let Animation::Keyframed(keys) = &mut map.animation {
                for key in keys {
                    key.time = key
                        .time
                        .checked_add(local)
                        .map_err(|_| BridgeError::InvalidTime)?;
                }
            }
        }
    }
    value.put(&mut map, next, offset);
    placement::set_retime_map(clip, map).map_err(|_| BridgeError::InvalidTime)
}

pub(crate) fn preview_retime(
    row: &mut Layer,
    id: Uuid,
    value: BridgeScalar,
) -> Result<(), BridgeError> {
    if let Some(converted) = layer(row)? {
        *row = converted;
    }
    let LayerKind::Sequence { clips } = &mut row.kind else {
        return Err(BridgeError::NotSequence);
    };
    let clip = clips
        .iter_mut()
        .find(|c| c.id == id)
        .ok_or(BridgeError::InvalidLayer)?;
    edit_retime(clip, value)
}

pub(crate) fn find(layer: &Layer, id: Uuid) -> Result<Cow<'_, Clip>, BridgeError> {
    if let LayerKind::Sequence { clips } = &layer.kind {
        return clips
            .iter()
            .find(|c| c.id == id)
            .map(Cow::Borrowed)
            .ok_or(BridgeError::InvalidLayer);
    }
    lumit_core::sequence::placement::from_layer(layer)
        .map_err(|_| BridgeError::InvalidTime)?
        .filter(|c| c.id == id)
        .map(Cow::Owned)
        .ok_or(BridgeError::InvalidLayer)
}

pub(crate) fn footage_at(
    doc: &lumit_core::model::Document,
    layer: &Layer,
    at: lumit_core::time::Rational,
) -> Option<lumit_core::multicam::Shown> {
    let local = at.checked_sub(layer.start_offset.0).ok()?;
    if let LayerKind::Sequence { clips } = &layer.kind {
        let clip = clips
            .iter()
            .filter(|c| c.place_start <= local && local < c.place_end())
            .max_by_key(|c| c.place_start)?;
        return lumit_core::multicam::footage_at(doc, clip, local);
    }
    if at < layer.in_point.0 || at >= layer.out_point.0 {
        return None;
    }
    let clip = lumit_core::sequence::placement::from_layer(layer).ok()??;
    lumit_core::multicam::footage_at(doc, &clip, local)
}
