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
    keep: impl Fn(lumit_core::fx::schema::FxCategory, &str) -> bool,
) -> Vec<BridgeEffectInfo> {
    lumit_core::fx::catalogue::BUILTIN_DEFS
        .definitions()
        .filter(|definition| keep(definition.category(), definition.name()))
        .filter(|definition| {
            !definition
                .name()
                .starts_with(lumit_core::fx::builtins::LFX_MATCH_PREFIX)
                || lumit_core::fx::lfx::is_installed(definition.name())
        })
        .map(|definition| {
            let (inputs, outputs) = crate::api::graph::catalogue_ports(&definition);
            let name = definition.name();
            if lumit_core::fx::builtins::audio_plugin_id(name).is_some() {
                return BridgeEffectInfo {
                    name: name.to_owned(),
                    label: definition.label().to_owned(),
                    category: NAMESPACE_AUDIO.to_owned(),
                    category_label: String::new(),
                    namespace: NAMESPACE_AUDIO.to_owned(),
                    inputs,
                    outputs,
                    other_names: Vec::new(),
                };
            }
            let plugin = lumit_ofx::discover::plugin_of(name);
            BridgeEffectInfo {
                name: name.to_owned(),
                label: definition.label().to_owned(),
                category: plugin.as_ref().map_or_else(
                    || crate::edits::fx_category_key(definition.category().grouping()).to_owned(),
                    |found| plugin_category_key(&found.grouping),
                ),
                category_label: plugin.as_ref().map_or_else(
                    || definition.category().grouping().label().to_owned(),
                    |found| found.grouping.clone(),
                ),
                namespace: if lumit_core::fx::catalogue::BUILTIN_DEFS
                    .builtins()
                    .any(|def| def.schema().match_name == name)
                {
                    NAMESPACE_BUILTIN
                } else if name.starts_with(lumit_core::fx::builtins::LFX_MATCH_PREFIX) {
                    NAMESPACE_LFX
                } else {
                    NAMESPACE_OFX
                }
                .to_owned(),
                inputs,
                outputs,
                other_names: lumit_import::map::table::other_names_of(name),
            }
        })
        .collect()
}
