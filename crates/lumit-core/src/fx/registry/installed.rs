use super::{AudioOpenContext, Catalogue, EffectDef, ParamId};
use crate::fx::audio_chain::AudioProcessor;
use crate::fx::schema::{ParamSchema, Parameter, PluginGroup, PluginSchema};
use crate::model::EffectInstance;
use std::any::Any;
use std::collections::BTreeMap;
use std::sync::{Arc, PoisonError};

pub trait AudioPlugin: Any + Send + Sync {
    fn schema(&self) -> &PluginSchema;
    fn audio_sidechain(&self) -> Option<(&str, u32)>;
    fn open_audio_routed(
        &self,
        state: Option<Vec<u8>>,
        values: &[(ParamId, f64)],
        rate: u32,
        context: AudioOpenContext,
    ) -> Option<Arc<dyn AudioProcessor>>;
    fn switched_off(&self) -> bool {
        false
    }
}

pub type Plugins = BTreeMap<String, Arc<dyn AudioPlugin>>;

#[derive(Clone)]
pub enum Definition {
    Fixed(&'static dyn EffectDef),
    Plugin(Arc<dyn AudioPlugin>),
}

impl Definition {
    pub fn get(name: &str) -> Option<Self> {
        crate::fx::builtins::audio_plugin_id(name)
            .and_then(|_| crate::fx::catalogue::BUILTIN_DEFS.plugin(name))
            .map(Self::Plugin)
            .or_else(|| crate::fx::builtins::def(name).map(Self::Fixed))
    }

    pub fn fixed(&self) -> Option<&'static dyn EffectDef> {
        match self {
            Self::Fixed(def) => Some(*def),
            Self::Plugin(_) => None,
        }
    }

    pub fn rows<'a>(
        &'a self,
        effect: &EffectInstance,
    ) -> impl Iterator<Item = Parameter<&'a str>> + 'a {
        let derived: &'a [Parameter<&'a str>] = self.derived(effect);
        self.params().chain(derived.iter().copied())
    }

    pub fn name(&self) -> &str {
        match self {
            Self::Fixed(def) => def.schema().match_name,
            Self::Plugin(plugin) => &plugin.schema().match_name,
        }
    }

    pub fn category(&self) -> crate::fx::schema::FxCategory {
        match self {
            Self::Fixed(def) => def.schema().category,
            Self::Plugin(plugin) => plugin.schema().category,
        }
    }

    pub fn label(&self) -> &str {
        match self {
            Self::Fixed(def) => def.schema().label,
            Self::Plugin(plugin) => &plugin.schema().label,
        }
    }

    pub fn version(&self) -> u32 {
        match self {
            Self::Fixed(def) => def.schema().version,
            Self::Plugin(plugin) => plugin.schema().version,
        }
    }

    pub fn audio_sidechain(&self) -> Option<(&str, u32)> {
        match self {
            Self::Fixed(def) => def.audio_sidechain(),
            Self::Plugin(plugin) => plugin.audio_sidechain(),
        }
    }

    pub fn params<'a>(&'a self) -> impl Iterator<Item = Parameter<&'a str>> + 'a {
        let (fixed, owned): (&'a [Parameter<&'a str>], &'a [Parameter<String>]) = match self {
            Self::Fixed(def) => (def.schema().params, &[]),
            Self::Plugin(plugin) => (&[], &plugin.schema().params),
        };
        fixed
            .iter()
            .copied()
            .chain(owned.iter().map(|row| Parameter {
                id: row.id.as_str(),
                label: row.label.as_str(),
                kind: row.kind,
                unit: row.unit,
            }))
    }

    pub fn derived(&self, effect: &EffectInstance) -> &'static [ParamSchema] {
        match self {
            Self::Fixed(def) => def.derived(effect),
            Self::Plugin(_) => &[],
        }
    }

    pub fn groups(&self) -> Vec<PluginGroup> {
        match self {
            Self::Fixed(def) => def
                .schema()
                .groups
                .iter()
                .map(|group| PluginGroup {
                    label: group.label.to_owned(),
                    params: group.params.iter().map(|id| (*id).to_owned()).collect(),
                    collapsed: group.collapsed,
                    visible_when: group.visible_when,
                    visible_when_lens_elements: group.visible_when_lens_elements,
                })
                .collect(),
            Self::Plugin(plugin) => plugin.schema().groups.clone(),
        }
    }
}

impl Catalogue {
    pub fn replace_plugins(&self, next: Plugins) {
        let mut current = self.audio.write().unwrap_or_else(PoisonError::into_inner);
        let old = std::mem::replace(&mut *current, next);
        drop(current);
        drop(old);
    }

    pub fn plugin(&self, name: &str) -> Option<Arc<dyn AudioPlugin>> {
        let audio = self.audio.read().unwrap_or_else(PoisonError::into_inner);
        audio
            .get(name)
            .or_else(|| audio.get(&crate::fx::catalogue::other_vst3_name(name)?))
            .cloned()
    }

    pub fn plugin_count(&self) -> usize {
        self.audio
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    pub fn definitions(&self) -> impl Iterator<Item = Definition> + '_ {
        let plugins: Vec<_> = self
            .audio
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .cloned()
            .map(Definition::Plugin)
            .collect();
        self.iter().map(Definition::Fixed).chain(plugins)
    }

    pub fn remove_registered(&self, name: &str) {
        if let Ok(mut extra) = self.extra.write() {
            extra.retain(|def| def.schema().match_name != name);
        }
    }
}
