use super::*;

#[frb(ignore)]
pub(super) fn presets_in(dir: &std::path::Path, extension: &str) -> Vec<BridgePresetInfo> {
    #[derive(serde::Deserialize)]
    struct Named {
        name: Option<String>,
        // Presence is the "is this actually one of ours" check — an effect
        // preset carries `effects`, a node group carries `nodes`. What is in
        // them is parsed properly at load time.
        effects: Option<serde_json::Value>,
        nodes: Option<serde_json::Value>,
        transform: Option<serde_json::Value>,
        animators: Option<serde_json::Value>,
    }
    let mut out: Vec<BridgePresetInfo> = Vec::new();
    for folder in crate::api::presets::folders_under(dir) {
        let Some(group) = crate::api::presets::group_of(dir, &folder) else {
            continue;
        };
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        out.extend(entries.filter_map(|entry| {
            let path = entry.ok()?.path();
            if !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
            {
                return None;
            }
            let text = std::fs::read_to_string(&path).ok()?;
            // It must at least be one of our documents with its list in it; the
            // saved display name wins, the file's stem stands in without one.
            let named: Named = serde_json::from_str(&text).ok()?;
            if !named
                .effects
                .as_ref()
                .or(named.nodes.as_ref())
                .is_some_and(serde_json::Value::is_array)
            {
                return None;
            }
            let name = named
                .name
                .filter(|n| !n.trim().is_empty())
                .or_else(|| Some(path.file_stem()?.to_string_lossy().into_owned()))?;
            let audio_only = named.effects.as_ref().and_then(|v| v.as_array()).map(|fx| {
                !fx.is_empty()
                    && fx.iter().all(|effect| {
                        effect
                            .pointer("/effect/match_name")
                            .and_then(|n| n.as_str())
                            .is_some_and(lumit_core::fx::builtins::is_audio_effect)
                    })
            });
            Some(BridgePresetInfo {
                audio_only,
                has_animators: named
                    .animators
                    .as_ref()
                    .and_then(|v| v.as_array())
                    .map(|a| !a.is_empty()),
                name,
                path: path.to_string_lossy().into_owned(),
                group: group.clone(),
                keyed: named.transform.is_some() || named.animators.is_some(),
            })
        }));
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

#[frb(ignore)]
pub(super) fn badge_of(effect: &EffectInstance) -> (Option<String>, Option<String>) {
    let name = effect.effect.match_name.as_str();
    // A switched-off **audio** plugin, first: the answer is the session's own
    // list rather than a recorded failure, and it outranks any stale note a
    // bake filed before the switch was flicked (AP5). The identifier is the
    // match name shorn of its prefix — exactly what `set_plugin_enabled`
    // wrote into the list.
    if lumit_core::fx::builtins::audio_plugin_id(name).is_some() && switched_off(name) {
        return (Some("plugin_disabled".to_owned()), None);
    }
    if let Some(why) = lumit_render::gpufx::ofx::error_of(effect.id) {
        // A switched-off plugin files the reason key itself, so the badge says
        // "switched off" rather than reporting it as a failure.
        return if why == lumit_ofx::discover::DISABLED_REASON {
            (Some("plugin_disabled".to_owned()), None)
        } else if why == lumit_render::voice::TOO_LONG {
            // Voice isolation given more sound than it will take: not a
            // failure of anything, and the headline says what to do.
            (Some("too_long".to_owned()), None)
        } else if name == "particulate" {
            (Some("shader_failed".to_owned()), Some(why))
        } else if lumit_core::fx::builtins::audio_plugin_id(name).is_some() {
            (Some("audio_plugin_failed".to_owned()), Some(why))
        } else {
            (Some("plugin_failed".to_owned()), Some(why))
        };
    }
    // An LFX effect answers for itself: missing names the extension to
    // install, a shader that is refused or will not compile says why as the
    // Custom shader's does, and one the graphics device was lost under twice
    // is switched off until Lumit restarts.
    if effect.effect.namespace == lumit_core::model::EffectNamespace::Lfx {
        use lumit_render::gpufx::lfx::{status, LfxStatus};
        let badge = |key: &str, detail| (Some(key.to_owned()), detail);
        return match status(name) {
            LfxStatus::Draws => (None, None),
            LfxStatus::Missing { extension } => badge("lfx_missing", Some(extension)),
            LfxStatus::SwitchedOff => badge("lfx_struck_off", None),
            LfxStatus::Refused(why) | LfxStatus::WontCompile(why) => {
                badge("shader_failed", Some(why))
            }
        };
    }
    // A Custom shader that does not compile is the one built-in that can wear a
    // badge (docs/impl/custom-shader.md §2.2). It is not a fault in Lumit and it
    // is not modal: the effect renders as identity, the values below are still
    // live and still saved, and the compiler's own sentence goes underneath.
    if let Some(why) = shader_error(effect) {
        return (Some("shader_failed".to_owned()), Some(why));
    }
    // An effect that asks a model for a plane, on a machine that has not got
    // the model (docs/impl/addons.md §6.1, §9). Not a failure and not modal:
    // the effect renders identity, its values are still live and still saved,
    // and the detail names the addon to install. Read off the installed-packs
    // snapshot, which is memory rather than a folder walk.
    if let Some(addon) = lumit_render::planes::addon_missing(effect) {
        return (Some("addon_missing".to_owned()), Some(addon));
    }
    // Voice isolation asks a model for the voice the same way, and passes its
    // sound through untouched until the model is there.
    if let Some(addon) = lumit_render::voice::addon_missing(effect) {
        return (Some("addon_missing".to_owned()), Some(addon));
    }
    if let Some(path) = unusable_file(effect) {
        return (Some("file_unusable".to_owned()), Some(path));
    }
    // `def`, so a **layer style** is an instance this build knows rather than
    // one wearing the "never heard of it" badge.
    if Definition::get(name).is_some() {
        return lumit_core::fx::effects::particulate::converted::badge(effect);
    }
    // Nothing answers to that name. An `ofx:` or `clap:` one is a plugin this
    // machine has not got — uninstalled, switched off before the scan, or a
    // project made on somebody else's machine; anything else is an effect from
    // a newer Lumit. Both are inert placeholders and neither is an error
    // (docs/12 §1, docs/08 §5) — an audio plugin's inertness being that its
    // link is left out of the chain and the sound goes through dry.
    if matches!(
        effect.effect.namespace,
        lumit_core::model::EffectNamespace::Ofx | lumit_core::model::EffectNamespace::Clap
    ) {
        let waiting = super::SILENT.load(std::sync::atomic::Ordering::Relaxed);
        let key = if waiting {
            "plugin_silent"
        } else {
            "plugin_missing"
        };
        (Some(key.to_owned()), None)
    } else {
        (Some("unknown_effect".to_owned()), None)
    }
}

#[frb(ignore)]
pub(super) fn switched_off(name: &str) -> bool {
    if let Some(ofx) = name.strip_prefix(lumit_core::fx::builtins::OFX_MATCH_PREFIX) {
        return lumit_ofx::discover::is_disabled(ofx);
    }
    lumit_core::fx::builtins::audio_plugin_id(name).is_some_and(|plugin| {
        lumit_aplug::ipc::broker::session_disabled()
            .lock()
            .is_ok_and(|list| list.contains(plugin))
    })
}

type Usable = std::collections::HashMap<(bool, String), (Option<std::time::SystemTime>, bool)>;

fn unusable_file(effect: &EffectInstance) -> Option<String> {
    static READ: std::sync::LazyLock<std::sync::Mutex<Usable>> =
        std::sync::LazyLock::new(Default::default);
    let ocio = match effect.effect.match_name.as_str() {
        "lut" => false,
        "ocio_file" => true,
        _ => return None,
    };
    let lumit_core::model::EffectValue::File(file) = effect.param("file")? else {
        return None;
    };
    let mut read = READ.lock().ok()?;
    file.paths
        .iter()
        .find(|path| {
            let stamp = std::fs::metadata(path).and_then(|m| m.modified()).ok();
            let key = (ocio, (*path).clone());
            match read.get(&key) {
                Some((at, usable)) if *at == stamp => !usable,
                _ => {
                    let usable = if ocio {
                        lumit_render::colour::file_artefact(path, false).is_some()
                    } else {
                        lumit_render::fxops::cube_of(path).is_some()
                    };
                    read.insert(key, (stamp, usable));
                    !usable
                }
            }
        })
        .cloned()
}
