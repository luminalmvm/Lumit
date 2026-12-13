pub(crate) mod sources;

use std::borrow::Cow;

use lumit_core::anim::{Animation, Property};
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
    picture: Layer,
    audio_name: String,
) -> Result<(Layer, Option<Layer>), BridgeError> {
    if !lumit_render::headless::AudioJobsBuilder::new().layer_has_audio(doc, &picture) {
        return Ok((picture, None));
    }
    let (picture, sound) = split_precomp_sound(picture, audio_name)?;
    Ok((picture, Some(sound)))
}

pub(crate) fn split_precomp_sound(
    mut picture: Layer,
    audio_name: String,
) -> Result<(Layer, Layer), BridgeError> {
    let mut sound_clip = placement::from_layer(&picture)
        .map_err(|_| BridgeError::InvalidTime)?
        .ok_or(BridgeError::InvalidLayer)?;
    let link = Uuid::now_v7();
    let mut picture_clip = sound_clip.clone();
    picture_clip.link = Some(link);
    picture_clip.audible = false;
    sound_clip.id = Uuid::now_v7();
    sound_clip.link = Some(link);
    sound_clip.audible = true;
    let mut sound = crate::edits::base_layer(
        audio_name,
        LayerKind::Sequence {
            clips: Default::default(),
        },
        picture.out_point.0,
        Default::default(),
    );
    sound.in_point = picture.in_point;
    sound.start_offset = picture.start_offset;
    sound.switches.solo = picture.switches.solo;
    sound.switches.locked = picture.switches.locked;
    sound.switches.audible = picture.switches.audible;
    sound.audio_only = true;
    sound.label = 1;
    sound.volume_db = std::mem::replace(&mut picture.volume_db, Property::zero());
    sound.pan = std::mem::replace(&mut picture.pan, Property::zero());
    sound.audio_routes = std::mem::take(&mut picture.audio_routes);
    sound.duck = picture.duck.take();
    let (rack, visual) = std::mem::take(&mut picture.effects)
        .into_iter()
        .partition(|fx| crate::api::effect::is_audio_effect(&fx.effect.match_name));
    sound.effects = rack;
    picture.effects = visual;
    if !sound.effects.is_empty() {
        sound.graph = picture.graph.clone();
        sound.graph.prune_rows(&sound.effects);
        picture.graph.prune_rows(&picture.effects);
    }
    sound.audio_gain_db = std::mem::take(&mut picture.audio_gain_db);
    sound.pitch_follows_speed = std::mem::take(&mut picture.pitch_follows_speed);
    for (layer, clip) in [(&mut picture, picture_clip), (&mut sound, sound_clip)] {
        layer.kind = LayerKind::Sequence {
            clips: vec![clip].into(),
        };
        layer.graph_inputs = None;
        layer.retime = None;
    }
    Ok((picture, sound))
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
    let track_name = crate::api::cut::place::track_name(
        outer.layers.iter().map(|layer| layer.name.as_str()),
        true,
    );
    let mut addition = None;
    for op in ops.iter_mut() {
        let Op::AddLayer { index, layer, .. } = op else {
            continue;
        };
        if layer.id == picture_id && !layer.is_adjustment() {
            let (picture, sound) = split_precomp_sound((**layer).clone(), track_name)?;
            **layer = picture;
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
