use crate::def::AudioEffectDef;
use crate::describe::PluginDescriptor;
use crate::discover::DiscoveredPlugin;
use crate::schema::{match_name, schema_of};
use lumit_core::fx::catalogue::BUILTIN_DEFS;
use lumit_core::fx::registry::installed::Plugins;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

pub struct Installed {
    pub module: PathBuf,
    pub descriptor: PluginDescriptor,
    pub definition: Arc<AudioEffectDef>,
    stamp: Option<(u64, u64)>,
}

pub fn current(name: &str) -> Option<Arc<Installed>> {
    let entry: Arc<dyn std::any::Any + Send + Sync> = BUILTIN_DEFS.plugin(name)?;
    entry.downcast().ok()
}

#[derive(Default)]
pub struct Changes {
    pub registered: Vec<String>,
    pub changed: bool,
}

pub fn publish(found: Vec<DiscoveredPlugin>) -> Changes {
    static PUBLISH: Mutex<()> = Mutex::new(());
    let found = found
        .into_iter()
        .map(|plugin| {
            let stamp = crate::discover::stamp_of(&plugin.module);
            (plugin, stamp)
        })
        .collect::<Vec<_>>();
    let serial = PUBLISH.lock().unwrap_or_else(PoisonError::into_inner);
    let mut next = Plugins::new();
    let mut keep = BTreeSet::new();
    let mut registered = Vec::new();
    for (plugin, stamp) in found {
        let name = plugin.match_name;
        if next.contains_key(&name) || name != match_name(&plugin.descriptor) {
            continue;
        }
        let old = current(&name).filter(|old| old.descriptor == plugin.descriptor);
        let definition = if let Some(old) = old {
            if old.module == plugin.module && old.stamp == stamp {
                keep.insert((plugin.module, stamp));
                next.insert(name, old);
                continue;
            }
            Arc::clone(&old.definition)
        } else {
            let Ok(schema) = schema_of(&plugin.descriptor) else {
                continue;
            };
            Arc::new(AudioEffectDef::new(&plugin.descriptor, schema))
        };
        registered.push(plugin.label);
        keep.insert((plugin.module.clone(), stamp));
        next.insert(
            name,
            Arc::new(Installed {
                module: plugin.module,
                descriptor: plugin.descriptor,
                definition,
                stamp,
            }),
        );
    }
    if registered.is_empty() && BUILTIN_DEFS.plugin_count() == next.len() {
        return Changes::default();
    }
    BUILTIN_DEFS.replace_plugins(next);
    let retired = crate::ipc::broker::retain_modules(&keep);
    drop(serial);
    drop(retired);
    Changes {
        registered,
        changed: true,
    }
}
