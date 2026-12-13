use super::{shown_at, transition, Clip, ClipSource, Shown};
use crate::model::{EffectInstance, Layer, LayerKind};

impl Clip {
    pub fn artwork_source(&self) -> Option<uuid::Uuid> {
        match self.source {
            ClipSource::Comp(source) => Some(source),
            ClipSource::Adjustment => self.adjustment_coverage,
            _ => None,
        }
    }
}

pub fn adjustment_coverage<'a>(
    doc: &'a crate::model::Document,
    picture: Option<Shown<'_>>,
    lt: f64,
) -> Option<(&'a crate::model::Composition, &'a Layer, f64)> {
    let Shown::One { clip, .. } = picture? else {
        return None;
    };
    let coverage = doc.comp(clip.adjustment_coverage?)?;
    let layer = coverage.layers.first().filter(|layer| layer.is_adjustment())?;
    Some((coverage, layer, clip.nested_time(coverage, lt)))
}

pub fn adjustment_gain(layer: &Layer, lt: f64) -> Option<f32> {
    let LayerKind::Sequence { clips } = &layer.kind else {
        return None;
    };
    match shown_at(clips, lt) {
        Shown::One { clip, gain } if clip.source == ClipSource::Adjustment => Some(gain as f32),
        _ => None,
    }
}

#[must_use]
pub fn worn_at(doc: &crate::model::Document, layer: &Layer, lt: f64) -> Option<Layer> {
    let (LayerKind::Sequence { clips }, false) = (&layer.kind, layer.audio_only) else {
        return None;
    };
    worn_for_picture(doc, layer, shown_at(clips, lt))
}

pub(crate) fn worn_for_picture(
    doc: &crate::model::Document,
    layer: &Layer,
    picture: Shown<'_>,
) -> Option<Layer> {
    let (shares, lead): (Vec<(&Clip, f64)>, &Clip) = match picture {
        Shown::Nothing => return None,
        Shown::One { clip, .. } => (vec![(clip, 1.0)], clip),
        Shown::Two {
            outgoing,
            incoming,
            gain,
            ..
        } => (
            // An overlap drawn apart draws each clip on its own, each with its own stack.
            if transition::drawn_apart(doc, layer, outgoing, incoming) {
                Vec::new()
            } else {
                vec![(outgoing, 1.0 - gain), (incoming, gain)]
            },
            if gain >= 0.5 { incoming } else { outgoing },
        ),
    };
    let stacked = |clip: &Clip| clip.fx && !clip.effects.is_empty();
    let adjustment = lead.source == ClipSource::Adjustment;
    if !adjustment && !shares.iter().any(|(clip, _)| stacked(clip)) && lead.blend.is_none() {
        return None;
    }
    let mut worn = layer.clone();
    worn.adjustment |= adjustment;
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
            if let crate::model::EffectValue::Float(mix) = &mut param.value {
                if let Some(scaled) = crate::anim::remapped(&mix.animation, share, 0.0) {
                    mix.animation = scaled;
                }
            }
        }
    }
}
