use super::*;

fn animated(p: &lumit_core::model::EffectParam) -> bool {
    use lumit_core::{
        anim::{Animation, Property},
        model::EffectValue as V,
    };
    let active = |p: &Property| !matches!(p.animation, Animation::Static(_));
    if p.seed_keys.as_ref().is_some_and(active) {
        return true;
    }
    match &p.value {
        V::Float(x) => active(x),
        V::Point(x, y) => active(x) || active(y),
        V::Colour(c) => c.iter().any(active),
        V::File(f) => active(&f.index),
        V::Gradient(stops) => stops
            .iter()
            .any(|s| active(&s.position) || active(&s.opacity) || s.colour.iter().any(active)),
        V::Choice(_)
        | V::Bool(_)
        | V::Seed(_)
        | V::Text(_)
        | V::Layer(_)
        | V::Clip(_)
        | V::Curve(_)
        | V::Shape(_)
        | V::MaskPath(_) => false,
    }
}

#[frb(ignore)]
pub(crate) fn instance(
    effect: &EffectInstance,
    offset: Rational,
    picture: bool,
    controls: bool,
) -> BridgeEffectInstanceInfo {
    let mut filled;
    let effect = if controls {
        filled = effect.clone();
        lumit_core::fx::builtins::backfill_builtin_params(std::slice::from_mut(&mut filled));
        fill_derived(&mut filled);
        &filled
    } else {
        effect
    };
    let (badge_reason, badge_detail) = badge_of(effect);

    let rows = controls
        .then(|| lumit_core::fx::builtins::def(effect.effect.match_name.as_str()))
        .flatten()
        .map(|def| def.row_state_on(effect, picture))
        .unwrap_or_default();
    let owned = |ids: Vec<&'static str>| ids.into_iter().map(str::to_owned).collect();
    BridgeEffectInstanceInfo {
        id: effect.id,
        name: effect.effect.match_name.clone(),
        custom_name: effect.custom_name.clone(),
        enabled: effect.enabled,
        audio: is_audio_effect(&effect.effect.match_name),
        values: effect
            .params
            .iter()
            .filter(|p| controls || animated(p))
            .map(|p| BridgeParamValue {
                id: p.id.to_string(),
                value: BridgeEffectValue::read_at(p, offset),
            })
            .collect(),
        linked_pairs: effect.linked_pairs.clone(),
        badge_reason,
        badge_detail,
        derived_params: if controls {
            derived_params_of(effect)
        } else {
            Vec::new()
        },
        hidden_rows: owned(rows.hidden),
        disabled_rows: owned(rows.disabled),
        row_options: rows
            .options
            .into_iter()
            .map(|(id, options)| BridgeRowOptions {
                id: id.to_owned(),
                options,
            })
            .collect(),
        row_labels: rows
            .labels
            .into_iter()
            .map(|(id, label)| BridgeRowLabel {
                id: id.to_owned(),
                label: label.to_owned(),
            })
            .collect(),
        node_graph_comp: lumit_core::fx::effects::node_graph::comp_of(effect),
    }
}
