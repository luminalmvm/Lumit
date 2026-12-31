use super::{shown_at, transition, Clip, ClipSource, Shown};
use crate::model::{EffectInstance, Layer, LayerKind};

pub const PLACEMENT: &str = "clip_transform";

pub const TRANSFORM_CROP: &str = "transform_crop";

pub fn is_transform_crop(effect: &EffectInstance) -> bool {
    effect.effect.match_name == "crop"
        && effect
            .extra
            .get(TRANSFORM_CROP)
            .and_then(serde_json::Value::as_bool)
            == Some(true)
}

pub fn is_intrinsic(effect: &EffectInstance) -> bool {
    effect.effect.match_name == "transform"
        && effect
            .extra
            .get(PLACEMENT)
            .and_then(serde_json::Value::as_bool)
            == Some(true)
}

impl Clip {
    pub fn picture_effects(&self, enabled: bool) -> impl Iterator<Item = &EffectInstance> {
        self.effects
            .iter()
            .filter(move |fx| (self.fx && enabled) || is_intrinsic(fx) || is_transform_crop(fx))
    }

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
    let layer = coverage
        .layers
        .first()
        .filter(|layer| layer.is_adjustment())?;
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
    worn_for_picture(doc, layer, shown_at(clips, lt), lt)
}

pub(crate) fn worn_for_picture(
    doc: &crate::model::Document,
    layer: &Layer,
    picture: Shown<'_>,
    lt: f64,
) -> Option<Layer> {
    worn_mixed(doc, layer, picture, lt, false)
}
pub(crate) fn worn_mixed(
    doc: &crate::model::Document,
    layer: &Layer,
    picture: Shown<'_>,
    lt: f64,
    mixed: bool,
) -> Option<Layer> {
    let (shares, lead) = match picture {
        Shown::Nothing => return None,
        Shown::One { clip, .. } => ([Some((clip, 1.0)), None], clip),
        Shown::Two {
            outgoing,
            incoming,
            gain,
            ..
        } => (
            if !mixed && transition::drawn_apart(doc, layer, outgoing, incoming) {
                [None, None]
            } else {
                [Some((outgoing, 1.0 - gain)), Some((incoming, gain))]
            },
            if gain >= 0.5 { incoming } else { outgoing },
        ),
    };
    let stacked = |clip: &Clip| {
        !super::transition::edge::empty(&clip.edges)
            || clip.placement.is_some()
            || (clip.fx && layer.switches.fx && !clip.effects.is_empty())
    };
    let visible = match picture {
        Shown::Nothing => return None,
        Shown::One { clip, .. } => [Some(clip), None],
        Shown::Two {
            outgoing, incoming, ..
        } => [Some(outgoing), Some(incoming)],
    };
    let wired = |clip: &Clip| {
        layer.switches.fx && clip.fx && clip.graph.as_ref().is_some_and(|g| !g.edges.is_empty())
    };
    let adjustment = lead.source == ClipSource::Adjustment;
    if !adjustment
        && !shares.iter().flatten().any(|(clip, _)| stacked(clip))
        && lead.masks.is_empty()
        && lead.paint.is_empty()
        && lead.blend.is_none()
        && !visible.iter().flatten().any(|clip| wired(clip))
    {
        return None;
    }
    let mut worn = layer.clone();
    worn.adjustment |= adjustment;
    if let (LayerKind::Sequence { clips }, true) = (
        &layer.kind,
        matches!(picture, Shown::One { .. }) && transition::keeps_to_itself(doc, layer, lead),
    ) {
        let mut alone = lead.clone();
        let index = clips.index();
        if index.joined(clips, lead, lead.place_start, true) {
            alone.fade_in.seconds = crate::time::Rational::ZERO;
        }
        if index.joined(clips, lead, lead.place_end(), false) {
            alone.fade_out.seconds = crate::time::Rational::ZERO;
        }
        worn.kind = LayerKind::Sequence {
            clips: vec![alone].into(),
        };
    }
    if matches!(picture, Shown::One { .. }) || shares[0].is_some() {
        for (index, stroke) in lead.paint.iter().enumerate() {
            let mut stroke = stroke.clone();
            super::geometry::shift_stroke(&mut stroke, lead.place_start)?;
            worn.paint.insert(index, stroke);
        }
        for mask in &lead.masks {
            let mut mask = mask.clone();
            super::geometry::shift_mask(&mut mask, lead.place_start)?;
            worn.masks.push(mask);
        }
    }
    for clip in visible.into_iter().flatten().filter(|clip| wired(clip)) {
        if let Some(graph) = &clip.graph {
            let from = worn.graph.nodes.len();
            worn.graph.nodes.extend_from_slice(&graph.nodes);
            crate::preset::shift_keys(&mut worn.graph.nodes[from..], clip.place_start);
            worn.graph.edges.extend_from_slice(&graph.edges);
        }
    }
    let mut effects = Vec::new();
    for (clip, share) in shares.into_iter().flatten() {
        if !stacked(clip) {
            continue;
        }
        let from = effects.len();
        effects.extend(clip.render_stack(layer.switches.fx).into_owned());
        let stack = &mut effects[from..];
        if !clip.place_start.is_zero() {
            crate::preset::shift_keys(stack, clip.place_start);
        }
        if share < 1.0 {
            scale_mix(stack, share);
        }
        if matches!(picture, Shown::One { .. }) {
            super::transition::edge::append(&mut effects, layer, clip, lt);
        }
    }
    if !effects.is_empty() {
        if layer.switches.fx {
            effects.append(&mut worn.effects);
        }
        worn.switches.fx = true;
        worn.effects = effects;
    }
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
