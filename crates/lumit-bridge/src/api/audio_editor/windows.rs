use super::{BridgeAudioEditorChrome, BridgeError, LayerReference};
use crate::api::layer::InstanceHome;
use lumit_aplug::def::InstanceSetup;
use lumit_aplug::describe::PluginDescriptor;
use lumit_aplug::editor::EditorSession;
use lumit_aplug::ipc::proto::{EditorChrome, EditorPlacement, EditorStatus, PortSetup};
use lumit_aplug::schema::ValueRoute;
use lumit_core::anim::{Animation, Keyframe, SideInterp};
use lumit_core::model::{EffectInstance, EffectValue, LayerKind};
use lumit_core::time::Rational;
use std::path::PathBuf;
use std::collections::BTreeMap;
use std::sync::Mutex;

static POSITIONS: Mutex<BTreeMap<String, [i32; 2]>> = Mutex::new(BTreeMap::new());
use uuid::Uuid;

pub(super) struct Editor {
    session: Mutex<Option<EditorSession>>,
    pending: Mutex<EditorStatus>,
    layer: LayerReference,
    id: Uuid,
    home: InstanceHome,
    descriptor: PluginDescriptor,
    name: String,
}

impl Editor {
    pub(super) fn open(
        layer: &LayerReference,
        id: Uuid,
        clip: Option<Uuid>,
        frame: i64,
        owner: u64,
        chrome: Option<BridgeAudioEditorChrome>,
    ) -> Result<Self, BridgeError> {
        let comp = layer.composition()?;
        let item = layer.item()?;
        if item.switches.locked {
            return Err(BridgeError::InvalidLayer);
        }
        let (home, effects, mono) = match clip {
            Some(id) => {
                let LayerKind::Sequence { clips } = &item.kind else {
                    return Err(BridgeError::InvalidLayer);
                };
                let clip = clips
                    .iter()
                    .find(|clip| clip.id == id)
                    .ok_or(BridgeError::InvalidEffect)?;
                (InstanceHome::Clip(id), &clip.effects, false)
            }
            None => (
                InstanceHome::Effects,
                &item.effects,
                !item.audio_routes.layout.is_stereo(),
            ),
        };
        let effect = effects
            .iter()
            .find(|effect| effect.id == id)
            .ok_or(BridgeError::InvalidEffect)?;
        let (module, descriptor) = descriptor_of(effect).ok_or(BridgeError::InvalidEffect)?;
        let at = effect_time(&comp, &item, home, frame)?;
        #[cfg(feature = "media")]
        let rate = crate::audio::plug_in_rate();
        #[cfg(not(feature = "media"))]
        let rate = 48_000;
        let setup = InstanceSetup {
            plugin_id: descriptor.id.clone(),
            state: effect.plugin_state_bytes(),
            params: parameters(effect, &descriptor, at),
            rate,
            offline: false,
        };
        let title = effect
            .custom_name
            .clone()
            .unwrap_or_else(|| descriptor.label.clone());
        let ports = PortSetup {
            mono,
            sidechain: clip.is_none() && item.audio_routes.sidechain_for(id).is_some(),
        };
        let name = effect.effect.match_name.clone();
        let origin = POSITIONS.lock().ok().and_then(|positions| positions.get(&name).copied());
        let placement = EditorPlacement {
            owner,
            origin,
            chrome: chrome.map(|chrome| EditorChrome {
                surface: chrome.surface,
                text: chrome.text,
                border: chrome.border,
                pressed: chrome.pressed,
                close_label: chrome.close_label,
            }),
        };
        let editor = EditorSession::open(id.as_u128(), &module, &setup, title, ports, placement)
            .map_err(|_| BridgeError::InvalidEffect)?;
        Ok(Self {
            session: Mutex::new(Some(editor)),
            pending: Mutex::new(EditorStatus::default()),
            layer: *layer,
            id,
            home,
            descriptor,
            name,
        })
    }

    pub(super) fn show(&self) -> Result<(), BridgeError> {
        let Some(session) = self.session.lock().map_err(|_| BridgeError::WriteFailed)?.take() else {
            return Err(BridgeError::InvalidEffect);
        };
        let result = session.show().map_err(|_| BridgeError::InvalidEffect);
        *self.session.lock().map_err(|_| BridgeError::WriteFailed)? = Some(session);
        result
    }

    pub(super) fn poll(&self, close: bool) -> Result<bool, BridgeError> {
        let Some(session) = self
            .session
            .lock()
            .map_err(|_| BridgeError::WriteFailed)?
            .take()
        else {
            return Ok(false);
        };
        let available = self.layer.document().ok().is_some_and(|doc| {
            doc.comp(self.layer.comp_id)
                .and_then(|comp| {
                    comp.layers
                        .iter()
                        .find(|layer| layer.id == self.layer.layer_id)
                })
                .is_some_and(|item| {
                    !item.switches.locked && find_effect(item, self.home, self.id).is_some()
                })
        });
        let status = session
            .poll(close || !available)
            .map_err(|_| BridgeError::InvalidEffect)?;
        let visible = status.visible;
        if let Some(origin) = status.origin {
            if let Ok(mut positions) = POSITIONS.lock() {
                if positions.len() < 128 || positions.contains_key(&self.name) {
                    positions.insert(self.name.clone(), origin);
                }
            }
        }
        if available {
            if let Some(state) = &status.state {
                session.accept_state(self.id.as_u128(), state);
            }
            *self.pending.lock().map_err(|_| BridgeError::WriteFailed)? = status;
        }
        if visible {
            *self.session.lock().map_err(|_| BridgeError::WriteFailed)? = Some(session);
        }
        Ok(visible)
    }

    pub(super) fn apply(&self, frame: i64) -> Result<bool, BridgeError> {
        let mut changes =
            std::mem::take(&mut *self.pending.lock().map_err(|_| BridgeError::WriteFailed)?);
        if changes.edits.is_empty() && changes.state.is_none() {
            return Ok(false);
        }
        let item = self.layer.item()?;
        if item.switches.locked {
            return Ok(false);
        }
        let at = effect_time(&self.layer.composition()?, &item, self.home, frame)?;
        let routes = lumit_aplug::schema::value_routes(&self.descriptor);
        if changes.edits.is_empty() {
            changes.edits.push(Vec::new());
        }
        let count = changes.edits.len();
        let mut changed = false;
        for (index, params) in changes.edits.into_iter().enumerate() {
            let state = (index + 1 == count).then(|| changes.state.take()).flatten();
            let item = self.layer.item()?;
            let Some(current) = find_effect(&item, self.home, self.id) else {
                break;
            };
            let mut next = current.clone();
            update_effect(
                &mut next,
                &self.descriptor,
                &routes,
                at,
                &params,
                state.as_deref(),
            );
            if next == *current {
                continue;
            }
            self.layer.with_instances(self.home, |effects| {
                let effect = effects
                    .iter_mut()
                    .find(|fx| fx.id == self.id)
                    .ok_or(BridgeError::InvalidEffect)?;
                update_effect(
                    effect,
                    &self.descriptor,
                    &routes,
                    at,
                    &params,
                    state.as_deref(),
                );
                Ok(())
            })?;
            changed = true;
        }
        Ok(changed)
    }
}

fn find_effect(
    item: &lumit_core::model::Layer,
    home: InstanceHome,
    id: Uuid,
) -> Option<&EffectInstance> {
    let effects = match (home, &item.kind) {
        (InstanceHome::Effects, _) => &item.effects,
        (InstanceHome::Clip(id), LayerKind::Sequence { clips }) => {
            &clips.iter().find(|clip| clip.id == id)?.effects
        }
        _ => return None,
    };
    effects.iter().find(|effect| effect.id == id)
}

fn update_effect(
    effect: &mut EffectInstance,
    descriptor: &PluginDescriptor,
    routes: &[ValueRoute],
    at: Rational,
    params: &[(u32, f64)],
    state: Option<&[u8]>,
) {
    if let Some(state) =
        state.filter(|state| effect.plugin_state_bytes().as_deref() != Some(*state))
    {
        effect.set_plugin_state(state);
    }
    for (id, value) in params {
        let Some(route) = routes.iter().find(|route| route.param == *id) else {
            continue;
        };
        let Some(param) = effect.params.iter_mut().find(|param| param.id == route.row) else {
            continue;
        };
        if let Some(bounds) = descriptor.params.iter().find(|param| param.id == *id) {
            if bounds.min.is_finite() && bounds.max.is_finite() && bounds.min <= bounds.max {
                place_value(&mut param.value, at, value.clamp(bounds.min, bounds.max));
            }
        }
    }
}

fn effect_time(
    comp: &lumit_core::model::Composition,
    item: &lumit_core::model::Layer,
    home: InstanceHome,
    frame: i64,
) -> Result<Rational, BridgeError> {
    let time = comp
        .frame_rate
        .time_of_frame(frame)
        .map_err(|_| BridgeError::InvalidTime)?
        .0;
    let local = time
        .checked_sub(item.start_offset.0)
        .map_err(|_| BridgeError::InvalidTime)?;
    if let InstanceHome::Clip(id) = home {
        let LayerKind::Sequence { clips } = &item.kind else {
            return Err(BridgeError::InvalidLayer);
        };
        let clip = clips
            .iter()
            .find(|clip| clip.id == id)
            .ok_or(BridgeError::InvalidEffect)?;
        return local
            .checked_sub(clip.place_start)
            .map_err(|_| BridgeError::InvalidTime);
    }
    Ok(local)
}

fn descriptor_of(effect: &EffectInstance) -> Option<(PathBuf, PluginDescriptor)> {
    let prefs = lumit_project::plugins::PluginPrefs::load_default();
    let cache: lumit_aplug::discover::ScanCache = serde_json::from_value(prefs.audio_cache).ok()?;
    cache.into_iter().find_map(|(module, cached)| {
        cached
            .described
            .into_iter()
            .find(|plugin| {
                !prefs.disabled.contains(&plugin.id)
                    && lumit_aplug::schema::match_name(plugin) == effect.effect.match_name
            })
            .map(|descriptor| (module, descriptor))
    })
}

fn parameters(
    effect: &EffectInstance,
    descriptor: &PluginDescriptor,
    time: Rational,
) -> Vec<(u32, f64)> {
    let routes = lumit_aplug::schema::value_routes(descriptor);
    descriptor
        .defaults()
        .into_iter()
        .map(|(id, default)| {
            let value = routes
                .iter()
                .find(|route| route.param == id)
                .and_then(|route| effect.params.iter().find(|param| param.id == route.row))
                .and_then(|param| match &param.value {
                    EffectValue::Float(property) => Some(property.value_at(time.to_f64())),
                    EffectValue::Choice(choice) => Some(f64::from(*choice)),
                    EffectValue::Bool(on) => Some(if *on { 1.0 } else { 0.0 }),
                    _ => None,
                });
            (
                id,
                value.filter(|value| value.is_finite()).unwrap_or(default),
            )
        })
        .collect()
}

fn place_value(value: &mut EffectValue, at: Rational, new: f64) {
    match value {
        EffectValue::Float(property) if property.value_at(at.to_f64()) == new => {}
        EffectValue::Float(property) => match &mut property.animation {
            Animation::Static(value) => *value = new,
            Animation::Keyframed(keys) => match keys.binary_search_by(|key| key.time.cmp(&at)) {
                Ok(index) => keys[index].value = new,
                Err(index) => keys.insert(
                    index,
                    Keyframe {
                        time: at,
                        value: new,
                        interp_in: SideInterp::Linear,
                        interp_out: SideInterp::Linear,
                    },
                ),
            },
            Animation::Expression(_) => {}
        },
        EffectValue::Choice(choice) => *choice = new.round() as u32,
        EffectValue::Bool(on) => *on = new >= 0.5,
        _ => {}
    }
}
