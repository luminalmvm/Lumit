use crate::def::AudioEffectDef;
use crate::describe::PluginDescriptor;
use crate::discover::DiscoveredPlugin;
use crate::schema::{match_name, schema_of};
use lumit_core::fx::{builtins::audio_plugin_id, catalogue::BUILTIN_DEFS, registry::EffectDef};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError, RwLock};

pub struct Installed {
    pub module: PathBuf,
    pub descriptor: PluginDescriptor,
    pub definition: &'static AudioEffectDef,
    stamp: Option<(u64, u64)>,
}

type Entries = BTreeMap<String, Arc<Installed>>;
static CURRENT: RwLock<Entries> = RwLock::new(BTreeMap::new());
static SCHEMAS: Mutex<BTreeMap<Vec<u8>, &'static AudioEffectDef>> = Mutex::new(BTreeMap::new());

fn definition(plugin: &PluginDescriptor) -> Option<&'static AudioEffectDef> {
    let key = bincode::serialize(&(
        match_name(plugin),
        &plugin.label,
        plugin.version.split('.').next(),
        plugin.rows().collect::<Vec<_>>(),
        plugin.ports.sidechain(),
    ))
    .ok()?;
    let mut schemas = SCHEMAS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(def) = schemas.get(&key) {
        return Some(*def);
    }
    let schema = Box::leak(Box::new(schema_of(plugin).ok()?));
    let def = Box::leak(Box::new(AudioEffectDef::new(plugin, schema)));
    schemas.insert(key, def);
    Some(def)
}

pub fn current(name: &str) -> Option<Arc<Installed>> {
    CURRENT
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .get(name)
        .cloned()
}

#[derive(Default)]
pub struct Changes {
    pub registered: Vec<String>,
    pub changed: bool,
}

pub fn publish(found: Vec<DiscoveredPlugin>) -> Changes {
    let mut next = Entries::new();
    let mut registered = Vec::new();
    for plugin in found {
        let name = plugin.match_name;
        if next.contains_key(&name) {
            continue;
        }
        let stamp = crate::discover::stamp_of(&plugin.module);
        if let Some(old) = current(&name).filter(|old| {
            old.module == plugin.module && old.stamp == stamp && old.descriptor == plugin.descriptor
        }) {
            next.insert(name, old);
            continue;
        }
        let Some(definition) = definition(&plugin.descriptor) else {
            continue;
        };
        registered.push(plugin.label);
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
    let mut installed = CURRENT.write().unwrap_or_else(PoisonError::into_inner);
    if registered.is_empty() && installed.len() == next.len() {
        return Changes::default();
    }
    let defs = next
        .values()
        .map(|active| active.definition as &'static dyn EffectDef)
        .collect();
    let keep = next
        .values()
        .map(|plugin| (plugin.module.clone(), plugin.stamp))
        .collect();
    let retired = std::mem::replace(&mut *installed, next);
    BUILTIN_DEFS.replace_registered(|name| audio_plugin_id(name).is_some(), defs);
    drop(installed);
    drop(retired);
    crate::ipc::broker::retain_modules(&keep);
    Changes {
        registered,
        changed: true,
    }
}
