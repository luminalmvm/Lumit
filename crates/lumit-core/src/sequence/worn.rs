use uuid::Uuid;

use super::{run, transition, Clip, ClipSource, Shown};
use crate::fx::follow::{stack_split, Follow};
use crate::model::{Document, EffectInstance, EffectNamespace, EffectValue, Layer, LayerKind};
use crate::time::Rational;

const PAST_THE_END: i64 = 86_400;

#[must_use]
pub fn at(doc: &Document, layer: &Layer, lt: f64, mixed: bool) -> Option<Layer> {
    let LayerKind::Sequence { clips } = &layer.kind else {
        return None;
    };
    if layer.audio_only {
        return None;
    }
    let mut alone = None;
    let (shares, lead): (Vec<(&Clip, f64)>, &Clip) = match super::shown_at(clips, lt) {
        Shown::Nothing => return None,
        Shown::One { clip, gain } => {
            alone = Some(gain);
            (vec![(clip, 1.0)], clip)
        }
        Shown::Two {
            outgoing,
            incoming,
            gain,
            ..
        } => (
            // An overlap drawn apart draws each clip on its own, each with its own stack.
            if !mixed && transition::drawn_apart(doc, layer, outgoing, incoming) {
                Vec::new()
            } else {
                vec![(outgoing, 1.0 - gain), (incoming, gain)]
            },
            if gain >= 0.5 { incoming } else { outgoing },
        ),
    };
    let stacked = |clip: &Clip| clip.fx && !clip.effects.is_empty();
    if !shares.iter().any(|(clip, _)| stacked(clip)) && lead.blend.is_none() {
        return None;
    }
    let mut worn = layer.clone();
    let mut effects = Vec::new();
    for (clip, share) in shares {
        if !stacked(clip) {
            continue;
        }
        let mut stack = clip.effects.clone();
        crate::preset::shift_keys(&mut stack, clip.place_start);
        if share < 1.0 {
            scale_mix(&mut stack, share);
        }
        effects.extend(stack);
    }
    if let Some(gain) = alone {
        by_itself(doc, &mut worn, lead, (&effects, gain));
    }
    effects.extend(worn.effects);
    worn.effects = effects;
    if let Some(blend) = lead.blend {
        worn.blend = blend;
    }
    Some(worn)
}

fn scale_mix(effects: &mut [EffectInstance], share: f64) {
    for effect in effects {
        for param in &mut effect.params {
            if param.id != crate::fx::schema::MIX_PARAM {
                continue;
            }
            if let EffectValue::Float(mix) = &mut param.value {
                if let Some(scaled) = crate::anim::remapped(&mix.animation, share, 0.0) {
                    mix.animation = scaled;
                }
            }
        }
    }
}

pub(crate) fn shows_other_moments(owner: Uuid, e: &EffectInstance) -> bool {
    e.enabled
        && e.effect.namespace == EffectNamespace::Builtin
        && crate::fx::builtins::def(&e.effect.match_name)
            .is_some_and(|def| def.wants_own_moments(e, owner))
}

fn by_itself(
    doc: &Document,
    worn: &mut Layer,
    clip: &Clip,
    (stack, gain): (&[EffectInstance], f64),
) {
    let LayerKind::Sequence { clips } = &worn.kind else {
        return;
    };
    let split = stack_split(doc, stack).filter(|(_, follow)| *follow != Follow::Moments);
    let steps = split.and_then(|(i, _)| stack.get(i));
    let Some(over) = steps.or_else(|| stack.iter().find(|e| shows_other_moments(worn.id, e)))
    else {
        return;
    };
    let whole = run::through(&run::ordered(clips), clip, &over.effect.match_name);
    let mut own: Vec<Clip> = whole.into_iter().cloned().collect();
    if steps.is_some() {
        for part in &mut own {
            let joined = super::joined_ends(clips, part);
            for (fade, joined) in [&mut part.fade_in, &mut part.fade_out]
                .into_iter()
                .zip(joined)
            {
                if joined {
                    *fade = Default::default();
                }
            }
        }
    } else {
        for part in &mut own {
            (part.fade_in, part.fade_out) = Default::default();
        }
        if let Some(last) = own.last_mut() {
            if let Some(longer) = played_on(doc, last) {
                *last = longer;
            }
        }
        if gain < 1.0 {
            let opacity = &mut worn.transform.opacity;
            if let Some(scaled) = crate::anim::remapped(&opacity.animation, gain, 0.0) {
                opacity.animation = scaled;
            }
        }
    }
    worn.kind = LayerKind::Sequence { clips: own };
}

fn played_on(doc: &Document, clip: &Clip) -> Option<Clip> {
    let mut on = clip.clone();
    on.source_out = clip.source_out.max(clip.source_in);
    if let ClipSource::Comp(_) = clip.source {
        let nested = crate::multicam::nested_for(doc, clip)?;
        if nested.template_timing().is_some() {
            return None;
        }
        let last = nested.duration.0.to_f64() - 1.0 / nested.frame_rate.fps().max(1.0);
        on.source_out = Rational::from_f64_on_grid(last, Rational::FLICK_DEN)
            .ok()?
            .max(clip.source_in);
    } else {
        on.source_out = on
            .source_out
            .checked_add(Rational::new(PAST_THE_END, 1).ok()?)
            .ok()?;
    }
    on.place_duration = clip
        .place_duration
        .checked_add(Rational::new(PAST_THE_END, 1).ok()?)
        .ok()?;
    Some(on)
}
