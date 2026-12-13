use super::{BridgeAudioEditorChrome, BridgeEditorPoll, BridgeError, LayerReference};
use crate::api::layer::InstanceHome;
use lumit_aplug::catalogue::Installed;
use lumit_aplug::def::InstanceSetup;
use lumit_aplug::describe::PluginDescriptor;
use lumit_aplug::editor::EditorSession;
use lumit_aplug::ipc::proto::{EditorChrome, EditorPlacement, EditorStatus, PortSetup};
use lumit_aplug::schema::ValueRoute;
use lumit_core::anim::{Animation, Keyframe, SideInterp};
use lumit_core::model::Document;
use lumit_core::model::{EffectInstance, EffectValue, LayerKind};
use lumit_core::time::Rational;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::Mutex;

static POSITIONS: Mutex<BTreeMap<String, [i32; 2]>> = Mutex::new(BTreeMap::new());
use uuid::Uuid;

pub(super) struct Editor {
    session: Mutex<Option<EditorSession>>,
    layer: LayerReference,
    id: Uuid,
    home: InstanceHome,
    installed: Arc<Installed>,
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
        let doc = layer.document()?;
        let comp = doc.comp(layer.comp_id).ok_or(BridgeError::InvalidComp)?;
        let item = comp
            .layers
            .iter()
            .find(|item| item.id == layer.layer_id)
            .ok_or(BridgeError::InvalidLayer)?;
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
        let installed = binding(effect).ok_or(BridgeError::InvalidEffect)?;
        let descriptor = &installed.descriptor;
        let time = comp
            .frame_rate
            .time_of_frame(frame)
            .map_err(|_| BridgeError::InvalidTime)?
            .0;
        let at = effect_time(item, home, time)?;
        #[cfg(feature = "media")]
        let rate = crate::audio::plug_in_rate();
        #[cfg(not(feature = "media"))]
        let rate = 48_000;
        let setup = InstanceSetup {
            plugin_id: descriptor.id.clone(),
            state: effect.plugin_state_bytes(),
            params: parameters(effect, descriptor, at),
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
        let origin = POSITIONS
            .lock()
            .ok()
            .and_then(|positions| positions.get(&name).copied());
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
        let key = lumit_core::fx::registry::AudioInstance {
            document: doc.id.as_u128(),
            effect: id.as_u128(),
        };
        let editor = EditorSession::open(key, &installed.module, &setup, title, ports, placement)
            .map_err(|_| BridgeError::InvalidEffect)?;
        Ok(Self {
            session: Mutex::new(Some(editor)),
            layer: layer.clone(),
            id,
            home,
            installed,
            name,
        })
    }

    pub(super) fn watch(&self, send: Arc<dyn Fn(bool) + Send + Sync>) -> Result<(), BridgeError> {
        let mut session = self
            .session
            .lock()
            .map_err(|_| BridgeError::WriteFailed)?
            .take()
            .ok_or(BridgeError::InvalidEffect)?;
        let result = session.watch(send).map_err(|_| BridgeError::InvalidEffect);
        *self.session.lock().map_err(|_| BridgeError::WriteFailed)? = Some(session);
        result
    }

    pub(super) fn show(&self) -> Result<(), BridgeError> {
        let Some(session) = self
            .session
            .lock()
            .map_err(|_| BridgeError::WriteFailed)?
            .take()
        else {
            return Err(BridgeError::InvalidEffect);
        };
        let result = session.show().map_err(|_| BridgeError::InvalidEffect);
        *self.session.lock().map_err(|_| BridgeError::WriteFailed)? = Some(session);
        result
    }

    fn locate(&self, doc: &Document) -> Option<LayerReference> {
        let comp = doc.comp(self.layer.comp_id)?;
        let row = comp
            .layers
            .iter()
            .find(|row| {
                row.id == self.layer.layer_id && find_effect(row, self.home, self.id).is_some()
            })
            .or_else(|| {
                comp.layers
                    .iter()
                    .find(|row| find_effect(row, self.home, self.id).is_some())
            })?;
        if row.switches.locked {
            return None;
        }
        let active = binding(find_effect(row, self.home, self.id)?)?;
        Arc::ptr_eq(&active, &self.installed).then_some(LayerReference {
            layer_id: row.id,
            ..self.layer.clone()
        })
    }

    pub(super) fn poll(&self, close: bool, frame: i64) -> Result<BridgeEditorPoll, BridgeError> {
        let Some(session) = self
            .session
            .lock()
            .map_err(|_| BridgeError::WriteFailed)?
            .take()
        else {
            return Ok(BridgeEditorPoll::default());
        };
        let available = self
            .layer
            .document()
            .ok()
            .is_some_and(|doc| self.locate(&doc).is_some());
        let status = session
            .poll(close || !available)
            .map_err(|_| BridgeError::InvalidEffect)?;
        if let Some(origin) = status.origin {
            if let Ok(mut positions) = POSITIONS.lock() {
                if positions.len() < 128 || positions.contains_key(&self.name) {
                    positions.insert(self.name.clone(), origin);
                }
            }
        }
        let visible = status.visible;
        let serial = status.edits.last().map(|edit| edit.serial);
        let change = if available && (serial.is_some() || status.state.is_some()) {
            self.apply(&session, status, frame)
        } else {
            Ok(false)
        };
        if let (Ok(_), Some(serial)) = (&change, serial) {
            session
                .accept(serial)
                .map_err(|_| BridgeError::InvalidEffect)?;
        }
        if visible {
            *self.session.lock().map_err(|_| BridgeError::WriteFailed)? = Some(session);
        }
        Ok(BridgeEditorPoll {
            visible,
            changed: change?,
        })
    }

    fn apply(
        &self,
        session: &EditorSession,
        mut status: EditorStatus,
        frame: i64,
    ) -> Result<bool, BridgeError> {
        let doc = self.layer.document()?;
        let comp = doc
            .comp(self.layer.comp_id)
            .ok_or(BridgeError::InvalidComp)?;
        #[cfg(feature = "media")]
        let clock = crate::audio::transport::for_mix(doc.id, comp.id);
        #[cfg(feature = "media")]
        let transit = status.reported.elapsed_ns().unwrap_or_default();
        let playhead = comp
            .frame_rate
            .time_of_frame(frame)
            .map_err(|_| BridgeError::InvalidTime)?
            .0;
        let descriptor = &self.installed.descriptor;
        let routes = self.installed.definition.routes();
        if status.edits.is_empty() {
            status.edits.push(Default::default());
        }
        let mut changed = false;
        let mut preview = BTreeMap::new();
        let count = status.edits.len();
        for (index, gesture) in status.edits.into_iter().enumerate() {
            let state = if index + 1 == count {
                status.state.as_deref()
            } else {
                None
            };
            let mut points = Vec::with_capacity(gesture.points.len());
            for point in gesture.points {
                #[cfg(feature = "media")]
                let at = clock
                    .as_ref()
                    .and_then(|clock| clock.event(point.age_ns.saturating_add(transit)))
                    .unwrap_or(playhead);
                #[cfg(not(feature = "media"))]
                let at = playhead;
                if let Some(route) = routes.iter().find(|route| route.param == point.param) {
                    preview.insert(route.id, point.value);
                    points.push((at, point.param, point.value));
                }
            }
            let moving = points.windows(2).any(|pair| pair[0].0 != pair[1].0);
            let mut retries = 0;
            loop {
                let base = self.layer.document()?;
                let Some(layer) = self.locate(&base) else {
                    break;
                };
                let active = base.comp(layer.comp_id).ok_or(BridgeError::InvalidComp)?;
                let item = active
                    .layers
                    .iter()
                    .find(|item| item.id == layer.layer_id)
                    .ok_or(BridgeError::InvalidLayer)?;
                let op = layer.stack_op(&base, self.home, |effects| {
                    let effect = effects
                        .iter_mut()
                        .find(|fx| fx.id == self.id)
                        .ok_or(BridgeError::InvalidEffect)?;
                    if let Some(state) =
                        state.filter(|state| effect.plugin_state_bytes().as_deref() != Some(*state))
                    {
                        effect.set_plugin_state(state);
                    }
                    for &(at, id, value) in &points {
                        let at = effect_time(item, self.home, at)?;
                        update_parameter(effect, descriptor, routes, at, id, value, moving);
                    }
                    Ok(())
                })?;
                let Some((op, _)) = op else {
                    break;
                };
                match layer.commit_stack(&base, op) {
                    Err(BridgeError::StaleEffectStack) if retries < 3 => {
                        retries += 1;
                    }
                    result => {
                        result?;
                        if let Some(state) = state {
                            session.accept_state(state);
                        }
                        changed = true;
                        break;
                    }
                }
            }
        }
        #[cfg(feature = "media")]
        if changed {
            crate::audio::transport::committed(
                self.layer.document()?,
                comp.id,
                self.id,
                &preview.into_iter().collect::<Vec<_>>(),
            );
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

fn update_parameter(
    effect: &mut EffectInstance,
    descriptor: &PluginDescriptor,
    routes: &[ValueRoute],
    at: Rational,
    id: u32,
    value: f64,
    moving: bool,
) {
    if !value.is_finite() {
        return;
    }
    let Some(route) = routes.iter().find(|route| route.param == id) else {
        return;
    };
    let Some(param) = effect.params.iter_mut().find(|param| param.id == route.row) else {
        return;
    };
    if let Some(bounds) = descriptor.params.iter().find(|param| param.id == id) {
        if bounds.min.is_finite() && bounds.max.is_finite() && bounds.min <= bounds.max {
            place_value(
                &mut param.value,
                at,
                value.clamp(bounds.min, bounds.max),
                moving,
            );
        }
    }
}

fn effect_time(
    item: &lumit_core::model::Layer,
    home: InstanceHome,
    time: Rational,
) -> Result<Rational, BridgeError> {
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

fn binding(effect: &EffectInstance) -> Option<Arc<Installed>> {
    let binding = lumit_aplug::catalogue::current(&effect.effect.match_name)?;
    if lumit_aplug::ipc::broker::session_disabled()
        .lock()
        .ok()?
        .contains(&binding.descriptor.id)
    {
        return None;
    }
    Some(binding)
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

fn place_value(value: &mut EffectValue, at: Rational, new: f64, moving: bool) {
    match value {
        EffectValue::Float(property) if !moving && property.value_at(at.to_f64()) == new => {}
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

#[test]
fn an_audio_gesture_keeps_its_start_and_distinct_points_in_the_same_picture_frame(
) -> Result<(), Box<dyn std::error::Error>> {
    let mut property = lumit_core::anim::Property::fixed(0.5);
    property.animation = Animation::Keyframed(vec![Keyframe {
        time: Rational::ZERO,
        value: 0.5,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    }]);
    let mut value = EffectValue::Float(property);
    let at = Rational::new(48000, 48000)?;
    let later = Rational::new(48512, 48000)?;
    place_value(&mut value, at, 0.5, true);
    place_value(&mut value, later, 0.8, true);
    place_value(&mut value, later, 0.75, true);
    let EffectValue::Float(property) = value else {
        return Err("lost property".into());
    };
    assert_eq!(property.value_at(0.75), 0.5);
    let Animation::Keyframed(keys) = property.animation else {
        return Err("lost animation".into());
    };
    assert_eq!(
        keys.iter().map(|k| (k.time, k.value)).collect::<Vec<_>>(),
        vec![(Rational::ZERO, 0.5), (at, 0.5), (later, 0.75)]
    );
    Ok(())
}
