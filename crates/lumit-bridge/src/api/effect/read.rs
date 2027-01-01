use super::*;

#[frb(ignore)]
pub(crate) fn clip_frames(effect: &EffectInstance) -> Option<BridgeParamInfo> {
    if !lumit_core::planes::has_clip_frames(effect) {
        return None;
    }
    let schema = lumit_core::fx::builtins::schema(&effect.effect.match_name)?;
    let param = schema.params.iter().find(|p| p.id == "frames")?;
    let mut info = super::parameters::bridge_param(param);
    if let BridgeParamKind::Choice {
        options, default, ..
    } = &mut info.kind
    {
        *options = lumit_core::planes::CLIP_FRAMES_OPTIONS
            .iter()
            .map(|s| s.to_string())
            .collect();
        *default = lumit_core::planes::CLIP_FRAMES_DEFAULT;
    }
    Some(info)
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
        part_of: lumit_core::fx::effects::particulate::systems::part_of(effect),
        hide_disabled_rows: controls
            && lumit_core::fx::builtins::def(effect.effect.match_name.as_str())
                .is_some_and(|def| def.hides_disabled_rows(effect)),
        transform_crop: lumit_core::sequence::effect_stack::is_transform_crop(effect),
        id: effect.id,
        name: effect.effect.match_name.clone(),
        custom_name: effect.custom_name.clone(),
        enabled: effect.enabled,
        audio: lumit_core::fx::builtins::is_audio_effect(&effect.effect.match_name),
        values: effect
            .params
            .iter()
            .filter(|p| controls || animation_of(p) != (false, false))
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
