use super::{BridgeError, LayerReference};
use crate::api::layer::InstanceHome;
use lumit_aplug::def::InstanceSetup;
use lumit_aplug::describe::PluginDescriptor;
use lumit_aplug::editor::{EditorChanges, EditorSession};
use lumit_aplug::ipc::proto::PortSetup;
use lumit_core::anim::{Animation, Keyframe, SideInterp};
use lumit_core::model::{EffectInstance, EffectValue, LayerKind};
use lumit_core::time::Rational;
use std::path::PathBuf;
use std::sync::Mutex;
use uuid::Uuid;

enum Session {
    Open(EditorSession),
    Closed(EditorChanges),
    Applied,
}

pub(super) struct Editor {
    inner: Mutex<Session>,
    layer: LayerReference,
    id: Uuid,
    home: InstanceHome,
    at: Rational,
    descriptor: PluginDescriptor,
}

impl Editor {
    pub(super) fn open(layer: &LayerReference, id: Uuid, clip: Option<Uuid>, frame: i64) -> Result<Self, BridgeError> {
        let comp = layer.composition()?;
        let item = layer.item()?;
        if item.switches.locked {
            return Err(BridgeError::InvalidLayer);
        }
        let time = comp.frame_rate.time_of_frame(frame).map_err(|_| BridgeError::InvalidTime)?.0;
        let local = time.checked_sub(item.start_offset.0).map_err(|_| BridgeError::InvalidTime)?;
        let (home, effects, at, mono) = match clip {
            Some(id) => {
                let LayerKind::Sequence { clips } = &item.kind else { return Err(BridgeError::InvalidLayer); };
                let clip = clips.iter().find(|clip| clip.id == id).ok_or(BridgeError::InvalidEffect)?;
                let at = local.checked_sub(clip.place_start).map_err(|_| BridgeError::InvalidTime)?;
                (InstanceHome::Clip(id), &clip.effects, at, false)
            }
            None => (InstanceHome::Effects, &item.effects, local, !item.audio_routes.layout.is_stereo()),
        };
        let effect = effects.iter().find(|effect| effect.id == id).ok_or(BridgeError::InvalidEffect)?;
        let (module, descriptor) = descriptor_of(effect).ok_or(BridgeError::InvalidEffect)?;
        let setup = InstanceSetup {
            plugin_id: descriptor.id.clone(),
            state: effect.plugin_state_bytes(),
            params: parameters(effect, &descriptor, at),
            rate: 48000,
            offline: false,
        };
        let title = effect.custom_name.clone().unwrap_or_else(|| descriptor.label.clone());
        let ports = PortSetup {
            mono,
            sidechain: clip.is_none() && item.audio_routes.sidechain_for(id).is_some(),
        };
        let editor = EditorSession::open(&module, &setup, title, ports).map_err(|_| BridgeError::InvalidEffect)?;
        Ok(Self {
            inner: Mutex::new(Session::Open(editor)),
            layer: *layer,
            id,
            home,
            at,
            descriptor,
        })
    }

    pub(super) fn poll(&self, close: bool) -> Result<bool, BridgeError> {
        let mut current = std::mem::replace(&mut *self.inner.lock().map_err(|_| BridgeError::WriteFailed)?, Session::Applied);
        let open = if let Session::Open(editor) = &mut current {
            if let Some(changes) = editor.poll(close).map_err(|_| BridgeError::InvalidEffect)? {
                current = Session::Closed(changes);
                false
            } else {
                true
            }
        } else {
            false
        };
        *self.inner.lock().map_err(|_| BridgeError::WriteFailed)? = current;
        Ok(open)
    }

    pub(super) fn apply(&self) -> Result<bool, BridgeError> {
        let Session::Closed(changes) = std::mem::replace(
            &mut *self.inner.lock().map_err(|_| BridgeError::WriteFailed)?, Session::Applied
        ) else { return Ok(false); };
        if changes.params.is_empty() && changes.state.is_none() {
            return Ok(false);
        }
        let routes = lumit_aplug::schema::value_routes(&self.descriptor);
        self.layer.with_instances(self.home, |effects| {
            let effect = effects.iter_mut().find(|fx| fx.id == self.id).ok_or(BridgeError::InvalidEffect)?;
            if let Some(state) = changes.state {
                effect.set_plugin_state(&state);
            }
            for (id, value) in changes.params {
                let Some(route) = routes.iter().find(|route| route.param == id) else { continue; };
                let Some(param) = effect.params.iter_mut().find(|param| param.id == route.row) else { continue; };
                if let Some(bounds) = self.descriptor.params.iter().find(|param| param.id == id) {
                    if bounds.min.is_finite() && bounds.max.is_finite() && bounds.min <= bounds.max {
                        place_value(&mut param.value, self.at, value.clamp(bounds.min, bounds.max));
                    }
                }
            }
            Ok(())
        })?;
        Ok(true)
    }
}

fn descriptor_of(effect: &EffectInstance) -> Option<(PathBuf, PluginDescriptor)> {
    let prefs = lumit_project::plugins::PluginPrefs::load_default();
    let cache: lumit_aplug::discover::ScanCache = serde_json::from_value(prefs.audio_cache).ok()?;
    cache.into_iter().find_map(|(module, cached)| {
        cached.described.into_iter().find(|plugin| {
            !prefs.disabled.contains(&plugin.id)
                && lumit_aplug::schema::match_name(plugin) == effect.effect.match_name
        }).map(|descriptor| (module, descriptor))
    })
}

fn parameters(effect: &EffectInstance, descriptor: &PluginDescriptor, time: Rational) -> Vec<(u32, f64)> {
    let routes = lumit_aplug::schema::value_routes(descriptor);
    descriptor.defaults().into_iter().map(|(id, default)| {
        let value = routes.iter().find(|route| route.param == id)
            .and_then(|route| effect.params.iter().find(|param| param.id == route.row))
            .and_then(|param| match &param.value {
                EffectValue::Float(property) => Some(property.value_at(time.to_f64())),
                EffectValue::Choice(choice) => Some(f64::from(*choice)),
                EffectValue::Bool(on) => Some(if *on { 1.0 } else { 0.0 }),
                _ => None,
            });
        (id, value.filter(|value| value.is_finite()).unwrap_or(default))
    }).collect()
}

fn place_value(value: &mut EffectValue, at: Rational, new: f64) {
    match value {
        EffectValue::Float(property) => match &mut property.animation {
            Animation::Static(value) => *value = new,
            Animation::Keyframed(keys) => match keys.binary_search_by(|key| key.time.cmp(&at)) {
                Ok(index) => keys[index].value = new,
                Err(index) => keys.insert(index, Keyframe {
                    time: at, value: new, interp_in: SideInterp::Linear, interp_out: SideInterp::Linear,
                }),
            },
            Animation::Expression(_) => {}
        },
        EffectValue::Choice(choice) => *choice = new.round() as u32,
        EffectValue::Bool(on) => *on = new >= 0.5,
        _ => {}
    }
}
