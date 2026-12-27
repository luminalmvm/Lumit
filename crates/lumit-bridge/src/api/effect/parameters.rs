use super::*;

pub(super) fn bridge_params(
    params: impl Iterator<Item = lumit_core::fx::schema::Parameter<&'static str>>,
) -> Vec<BridgeParamInfo> {
    use lumit_core::fx::schema::ParamKind;

    let params: Vec<_> = params.collect();
    let ceiling = |id: &str| {
        params.iter().find_map(|p| match p.kind {
            ParamKind::Colour { range, .. } if p.id == id => Some(range.1),
            _ => None,
        })
    };
    params
        .iter()
        .map(|param| {
            let mut info = bridge_param(param);
            if let BridgeParamKind::Gradient { from, max, .. } = &mut info.kind {
                *max = ceiling(from).unwrap_or(1.0);
            }
            info
        })
        .collect()
}

#[frb(ignore)]
pub(super) fn bridge_param(param: &lumit_core::fx::schema::Parameter<&str>) -> BridgeParamInfo {
    use lumit_core::fx::schema::ParamKind;

    let kind = match param.kind {
        ParamKind::Float {
            default,
            slider,
            hard,
        } => BridgeParamKind::Float {
            default,
            slider_min: slider.0,
            slider_max: slider.1,
            hard_min: hard.0,
            hard_max: hard.1,
        },
        // A closed range crosses as its own kind now that the
        // panel draws one: a track and thumb with the value beside it.
        // The *value* still crosses as a Float scalar, so the row keeps
        // every float path — keyframes, the graph editor, the
        // expression seed — exactly as an Int row does.
        ParamKind::Slider {
            default,
            range,
            log,
        } => BridgeParamKind::Slider {
            default,
            min: range.0,
            max: range.1,
            log,
        },
        ParamKind::Int {
            default,
            slider,
            hard,
        } => BridgeParamKind::Int {
            default,
            slider_min: slider.0,
            slider_max: slider.1,
            hard_min: hard.0,
            hard_max: hard.1,
        },
        ParamKind::Choice {
            options,
            default,
            dividers_after,
        } => BridgeParamKind::Choice {
            options: options.iter().map(|o| (*o).to_owned()).collect(),
            default,
            dividers_after: dividers_after.to_vec(),
        },
        ParamKind::Bool { default } => BridgeParamKind::Bool { default },
        ParamKind::Colour { default, range } => BridgeParamKind::Colour {
            default: default.to_vec(),
            min: range.0,
            max: range.1,
        },
        ParamKind::Seed => BridgeParamKind::Seed,
        ParamKind::File {
            filter,
            filter_name,
        } => BridgeParamKind::File {
            filter: filter.iter().map(|f| (*f).to_owned()).collect(),
            filter_name: filter_name.to_owned(),
        },
        ParamKind::Angle { default, dial_step } => BridgeParamKind::Angle { default, dial_step },
        ParamKind::ColourName { role } => BridgeParamKind::ColourName {
            role: match role {
                lumit_core::fx::colour_name::ColourNameRole::Space => BridgeColourNameRole::Space,
                lumit_core::fx::colour_name::ColourNameRole::Display => {
                    BridgeColourNameRole::Display
                }
                lumit_core::fx::colour_name::ColourNameRole::View => BridgeColourNameRole::View,
                lumit_core::fx::colour_name::ColourNameRole::Look => BridgeColourNameRole::Look,
                lumit_core::fx::colour_name::ColourNameRole::Config => BridgeColourNameRole::Config,
            },
        },
        ParamKind::Text { default } => BridgeParamKind::Text {
            default: default.to_owned(),
        },
        // `self_default` is an engine-side instantiation detail —
        // the panel draws the same picker either way, and
        // the value it edits already carries the layer id.
        ParamKind::Layer { .. } => BridgeParamKind::Layer,
        // Nothing to send: the list a clip row offers is the chosen layer's
        // clips, which the read model already carries.
        ParamKind::Clip => BridgeParamKind::Clip,
        // Turbiniu's second guide follows its first when unset, as the draw
        // builder has it, so it is named for that.
        ParamKind::MaskPath { self_default } => BridgeParamKind::MaskPath {
            unset: match (self_default, param.id) {
                (true, _) => BridgeUnsetMask::FirstMask,
                (false, "mask_2") => BridgeUnsetMask::FirstPath,
                (false, _) => BridgeUnsetMask::Nothing,
            },
        },
        // The declared shape, which is what Reset goes back to.
        ParamKind::Curve { default } => BridgeParamKind::Curve {
            default: default.iter().map(|xy| xy.to_vec()).collect(),
        },
        ParamKind::Shape => BridgeParamKind::Shape,
        ParamKind::Gradient { from, to } => BridgeParamKind::Gradient {
            from: from.to_owned(),
            to: to.to_owned(),
            max: 1.0,
        },
        // A button. The row crosses so the panel can draw one;
        // the *value* never does, because there is none — the press
        // goes back as an event on the owning layer
        // (`fire_effect_action`), not as a write.
        ParamKind::Action => BridgeParamKind::Action,
    };
    BridgeParamInfo {
        id: param.id.to_owned(),
        label: param.label.to_owned(),
        kind,
        unit: bridge_unit(param.unit),
        derived: false,
    }
}

/// One **derived** row, as the panel reads it: [`bridge_param`] with the flag
/// set, and nothing else different, because nothing else is.
#[frb(ignore)]
pub(super) fn bridge_derived_param(param: &lumit_core::fx::schema::ParamSchema) -> BridgeParamInfo {
    BridgeParamInfo {
        derived: true,
        ..bridge_param(param)
    }
}

#[frb(ignore)]
pub(super) fn list_parameter_groups(effect: String) -> Vec<BridgeParamGroup> {
    // The **whole** catalogue: a plugin's parameters have to reach Effect
    // controls exactly as a built-in's do, and `BUILTINS` is the compile-time
    // half alone. `def` rather than the catalogue itself, so a
    // **layer style** answers here too: styles are a second list, and a
    // style's rows are drawn by these same widgets.
    let Some(def) = Definition::get(&effect) else {
        return Vec::new();
    };
    def.groups()
        .into_iter()
        .map(|g| BridgeParamGroup {
            label: g.label,
            params: g.params,
            collapsed: g.collapsed,
            // The per-element rows become an ordinary "this sibling
            // Choice holds one of these" rule, resolved from the lens library
            // here so the frontend needs no new mechanism and no notion of an
            // element. The two conditions are mutually exclusive by
            // construction: a group declares one or the other.
            visible_when_param: match (g.visible_when, g.visible_when_lens_elements) {
                (Some((id, _)), _) => Some(id.to_owned()),
                (None, Some(_)) => Some(LENS_PICK_PARAM.to_owned()),
                (None, None) => None,
            },
            visible_when_values: match (g.visible_when, g.visible_when_lens_elements) {
                (Some((_, vs)), _) => vs.to_vec(),
                (None, Some(n)) => {
                    let lenses = lumit_core::fx::lens_flare::coating::lenses_with_at_least(n);
                    // **An empty set means "always visible"** (see
                    // `BridgeParamGroup`), which is the opposite of what an
                    // unreachable threshold wants: no bundled lens has
                    // nineteen elements, so element 19's row must never draw
                    // rather than always draw. A set holding one impossible
                    // index says that in the vocabulary the panel already has.
                    if lenses.is_empty() {
                        vec![u32::MAX]
                    } else {
                        lenses
                    }
                }
                (None, None) => Vec::new(),
            },
        })
        .collect()
}

#[frb(ignore)]
pub(super) fn list_enabled_when(effect: String) -> Vec<BridgeEnabledWhen> {
    // The **whole** catalogue: a plugin's parameters have to reach Effect
    // controls exactly as a built-in's do, and `BUILTINS` is the compile-time
    // half alone. `def` rather than the catalogue itself, so a
    // **layer style** answers here too: styles are a second list, and a
    // style's rows are drawn by these same widgets.
    let Some(schema) =
        lumit_core::fx::builtins::def(&effect).map(lumit_core::fx::registry::EffectDef::schema)
    else {
        return Vec::new();
    };
    schema
        .enabled_when
        .iter()
        .map(|r| BridgeEnabledWhen {
            param: r.param.to_owned(),
            on: r.on.to_owned(),
            cond: crate::enabled_rules::cond(r.cond),
        })
        .collect()
}

#[frb(ignore)]
pub(super) fn fill_derived(effect: &mut EffectInstance) -> Vec<String> {
    let Some(def) = lumit_core::fx::builtins::def(effect.effect.match_name.as_str()) else {
        return Vec::new();
    };
    let mut added = Vec::new();
    // The ids the instance holds, once: a Mesh warp's grid derives thousands
    // of rows, and asking the list for each one was millions of comparisons
    // on every read of the model.
    let held: std::collections::HashMap<String, usize> = effect
        .params
        .iter()
        .enumerate()
        .map(|(at, p)| (p.id.clone(), at))
        .collect();
    // `derived` answers `&'static [ParamSchema]` — a session-lived parse cache,
    // not a borrow of the instance — so the read is over before the write.
    for param in def.derived(effect) {
        let Some(value) = lumit_core::fx::builtins::default_param_value(&param.kind) else {
            continue;
        };
        match held.get(param.id).map(|at| &mut effect.params[*at].value) {
            Some(kept) if std::mem::discriminant(kept) != std::mem::discriminant(&value) => {
                *kept = value;
            }
            Some(_) => {}
            None => {
                effect.params.push(EffectParam::new(param.id, value));
                added.push(param.id.to_owned());
            }
        }
    }
    added
}

/// The rows an instance's own source declares, as the panel reads them.
#[frb(ignore)]
pub(super) fn derived_params_of(effect: &EffectInstance) -> Vec<BridgeParamInfo> {
    lumit_core::fx::builtins::def(effect.effect.match_name.as_str())
        .map(|def| {
            def.derived(effect)
                .iter()
                .map(bridge_derived_param)
                .collect()
        })
        .unwrap_or_default()
}

/// Whether any channel of a stored value carries keyframes, and whether any
/// is driven by an expression — the two things removing the row would take
/// with it.
#[frb(ignore)]
pub(super) fn animation_of(param: &EffectParam) -> (bool, bool) {
    use lumit_core::anim::Animation;
    let mut keyframed = false;
    let mut expression = false;
    param.for_each_property(|p| {
        keyframed |= p.is_animated();
        expression |= matches!(p.animation, Animation::Expression(_));
    });
    (keyframed, expression)
}
