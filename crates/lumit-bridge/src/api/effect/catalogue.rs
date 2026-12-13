use super::*;

#[frb(ignore)]
fn plugin_category_key(grouping: &str) -> String {
    if grouping.is_empty() {
        NAMESPACE_OFX.to_owned()
    } else {
        format!("{NAMESPACE_OFX}/{grouping}")
    }
}

#[frb(ignore)]
pub(super) fn catalogue(
    keep: impl Fn(lumit_core::fx::schema::FxCategory) -> bool,
) -> Vec<BridgeEffectInfo> {
    lumit_core::fx::catalogue::BUILTIN_DEFS
        .iter()
        .map(lumit_core::fx::registry::EffectDef::schema)
        .filter(|schema| keep(schema.category))
        .filter(|schema| {
            !schema
                .match_name
                .starts_with(lumit_core::fx::builtins::LFX_MATCH_PREFIX)
                || lumit_core::fx::lfx::is_installed(schema.match_name)
        })
        .map(|schema| {
            let (inputs, outputs) = crate::api::graph::catalogue_ports(schema.match_name);
            let plugin = lumit_ofx::discover::plugin_of(schema.match_name);
            if lumit_core::fx::builtins::audio_plugin_id(schema.match_name).is_some() {
                return BridgeEffectInfo {
                    name: schema.match_name.to_owned(),
                    label: schema.label.to_owned(),
                    category: NAMESPACE_AUDIO.to_owned(),
                    category_label: String::new(),
                    namespace: NAMESPACE_AUDIO.to_owned(),
                    inputs,
                    outputs,
                    other_names: Vec::new(),
                };
            }
            BridgeEffectInfo {
                name: schema.match_name.to_owned(),
                label: schema.label.to_owned(),
                category: plugin.as_ref().map_or_else(
                    || crate::edits::fx_category_key(schema.category.grouping()).to_owned(),
                    |found| plugin_category_key(&found.grouping),
                ),
                category_label: plugin.as_ref().map_or_else(
                    || schema.category.grouping().label().to_owned(),
                    |found| found.grouping.clone(),
                ),
                namespace: if lumit_core::fx::catalogue::BUILTIN_DEFS
                    .builtins()
                    .any(|def| def.schema().match_name == schema.match_name)
                {
                    NAMESPACE_BUILTIN
                } else if schema
                    .match_name
                    .starts_with(lumit_core::fx::builtins::LFX_MATCH_PREFIX)
                {
                    NAMESPACE_LFX
                } else {
                    NAMESPACE_OFX
                }
                .to_owned(),
                inputs,
                outputs,
                other_names: lumit_import::map::table::other_names_of(schema.match_name),
            }
        })
        .collect()
}
