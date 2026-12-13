//! Buses and sends across the bridge: adding a Bus layer, and where a
//! layer's sound goes ([`lumit_core::routes`]).
//!
//! A layer's routing rides in on [`crate::api::layer::BridgeLayerInfo`], so
//! the Audio timeline draws it without asking. Every change goes back as the
//! whole routing in one call, one undo step.

use flutter_rust_bridge::frb;
use lumit_core::routes::{AudioRoutes, AudioSend};
use uuid::Uuid;

use crate::api::effect::BridgeScalar;
use crate::api::layer::LayerReference;
use crate::api::{composition::CompositionReference, BridgeError};

#[frb(non_opaque)]
pub struct BridgeSidechainSource {
    pub id: Uuid,
    pub name: String,
    pub allowed: bool,
}

#[frb(non_opaque)]
pub struct BridgeSidechainOptions {
    pub port: String,
    pub selected: Option<Uuid>,
    pub listening: bool,
    pub sources: Vec<BridgeSidechainSource>,
}

#[frb(non_opaque)]
pub struct BridgeSidechainAssignment {
    pub effect: Uuid,
    pub source: String,
}

#[frb(non_opaque)]
pub struct BridgeSidechainMonitor {
    pub source: String,
    pub layer: String,
    pub effect_label: String,
    pub custom_name: Option<String>,
}

/// One send: the bus, how much goes to it in dB, whether it is taken
/// before the layer's Volume and Pan, and whether it is muted.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeSend {
    pub bus: Uuid,
    pub level: BridgeScalar,
    pub pre: bool,
    #[frb(default = false)]
    pub muted: bool,
}

/// A layer's sends as the read model carries them.
#[frb(ignore)]
pub(crate) fn bridge_sends(layer: &lumit_core::model::Layer) -> Vec<BridgeSend> {
    layer
        .audio_routes
        .sends
        .iter()
        .map(|s| BridgeSend {
            bus: s.bus,
            level: BridgeScalar::read_at(&s.level_db, layer.start_offset.0),
            pre: s.pre,
            muted: s.muted,
        })
        .collect()
}

impl CompositionReference {
    #[frb(sync)]
    pub fn audio_sidechain_monitor(&self) -> Result<Option<BridgeSidechainMonitor>, BridgeError> {
        #[cfg(feature = "media")]
        {
            let Some(effect) = crate::audio::monitored_sidechain(self.id) else {
                return Ok(None);
            };
            let doc = self.document()?;
            let Some((layer, instance, source)) = doc
                .comp(self.id)
                .and_then(|comp| crate::audio::sidechain_route(comp, effect))
            else {
                crate::audio::stop_sidechain(self.id, Some(effect));
                return Ok(None);
            };
            let name = &instance.effect.match_name;
            Ok(Some(BridgeSidechainMonitor {
                source: source.name.clone(),
                layer: layer.name.clone(),
                effect_label: lumit_core::fx::builtins::schema(name)
                    .map_or_else(|| name.clone(), |schema| schema.label.to_owned()),
                custom_name: instance.custom_name.clone(),
            }))
        }
        #[cfg(not(feature = "media"))]
        Ok(None)
    }

    #[frb(sync)]
    pub fn audio_stop_sidechain_monitor(&self) {
        #[cfg(feature = "media")]
        crate::audio::stop_sidechain(self.id, None);
    }

    #[frb(sync)]
    pub fn audio_sidechains(&self) -> Result<Vec<BridgeSidechainAssignment>, BridgeError> {
        let comp = self.composition()?;
        let names: std::collections::BTreeMap<_, _> = comp
            .layers
            .iter()
            .map(|layer| (layer.id, &layer.name))
            .collect();
        Ok(comp
            .layers
            .iter()
            .flat_map(|layer| &layer.audio_routes.sidechains)
            .filter_map(|route| {
                Some(BridgeSidechainAssignment {
                    effect: route.effect,
                    source: (*names.get(&route.source)?).clone(),
                })
            })
            .collect())
    }

    /// Add a Bus layer, named after how many the comp already has. One undo
    /// step.
    #[frb(sync)]
    pub fn add_bus_layer(&self, row: Option<u32>) -> Result<LayerReference, BridgeError> {
        let comp = self.composition()?;
        let n = comp.layers.iter().filter(|l| l.is_bus()).count() + 1;
        let mut layer = crate::edits::base_layer(
            format!("Bus {n}"),
            lumit_core::model::LayerKind::Null,
            comp.duration.0,
            crate::edits::centred_transform(
                f64::from(comp.width),
                f64::from(comp.height),
                comp.width,
                comp.height,
            ),
        );
        layer.audio_only = true;
        let id = layer.id;
        let state = self.project()?;
        let state = state.write().map_err(|_| BridgeError::WriteFailed)?;
        state
            .store
            .commit(lumit_core::ops::Op::AddLayer {
                comp: self.id,
                index: crate::api::composition::insert_row(row, comp.layers.len()),
                layer: Box::new(layer),
            })
            .map_err(BridgeError::OpError)?;
        Ok(LayerReference::new(self.project, self.id, id))
    }
}

impl LayerReference {
    #[frb(sync)]
    pub fn audio_sidechain_options(
        &self,
        effect: Uuid,
    ) -> Result<Option<BridgeSidechainOptions>, BridgeError> {
        let layer = self.item()?;
        let Some((port, _)) = sidechain_port(&layer, effect) else {
            return Ok(None);
        };
        let comp = self.composition()?;
        let selected = layer.audio_routes.sidechain_for(effect);
        let mut routes = layer.audio_routes.clone();
        let sources = comp
            .layers
            .iter()
            .filter(|source| source.id != layer.id && source.audio_only)
            .map(|source| {
                routes.set_sidechain(effect, Some(source.id));
                BridgeSidechainSource {
                    id: source.id,
                    name: source.name.clone(),
                    allowed: lumit_core::routes::check_routes(
                        &comp,
                        layer.id,
                        &routes,
                        layer.duck.as_ref(),
                    )
                    .is_ok(),
                }
            })
            .collect();
        #[cfg(feature = "media")]
        let listening = crate::audio::monitored_sidechain(self.comp_id) == Some(effect)
            && crate::audio::sidechain_route(&comp, effect).is_some();
        #[cfg(not(feature = "media"))]
        let listening = false;
        Ok(Some(BridgeSidechainOptions {
            port: port.to_owned(),
            selected,
            listening,
            sources,
        }))
    }

    #[frb(sync)]
    pub fn listen_audio_sidechain(&self, effect: Uuid, listen: bool) -> Result<(), BridgeError> {
        if !listen {
            #[cfg(feature = "media")]
            crate::audio::stop_sidechain(self.comp_id, Some(effect));
            return Ok(());
        }
        let doc = self.document()?;
        #[cfg(feature = "media")]
        {
            let (layer, _, _) = doc
                .comp(self.comp_id)
                .and_then(|comp| crate::audio::sidechain_route(comp, effect))
                .filter(|(layer, _, _)| layer.id == self.layer_id)
                .ok_or(BridgeError::InvalidEffect)?;
            let (_, channels) = sidechain_port(layer, effect).ok_or(BridgeError::InvalidEffect)?;
            crate::audio::listen_sidechain(self.comp_id, effect, channels == 1, doc);
        }
        #[cfg(not(feature = "media"))]
        let _ = doc;
        Ok(())
    }

    #[frb(sync)]
    pub fn set_audio_sidechain(
        &self,
        effect: Uuid,
        source: Option<Uuid>,
    ) -> Result<(), BridgeError> {
        let layer = self.item()?;
        if layer.switches.locked || sidechain_port(&layer, effect).is_none() {
            return Err(BridgeError::InvalidEffect);
        }
        let mut routes = layer.audio_routes.clone();
        routes.set_sidechain(effect, source);
        self.commit_audio_routes(routes)?;
        if source.is_none() {
            self.listen_audio_sidechain(effect, false)?;
        }
        Ok(())
    }

    /// Route this layer's sound to `output` (a Bus layer, or `None` for the
    /// master) and set its sends, as one undoable step.
    #[frb(sync)]
    pub fn set_audio_routes(
        &self,
        output: Option<Uuid>,
        sends: Vec<BridgeSend>,
    ) -> Result<(), BridgeError> {
        let layer = self.item()?;
        let offset = layer.start_offset.0;
        let sends = sends
            .into_iter()
            .map(|s| {
                let mut level_db = lumit_core::anim::Property::zero();
                level_db.animation = s.level.animation_at(offset)?;
                Ok(AudioSend {
                    bus: s.bus,
                    level_db,
                    pre: s.pre,
                    muted: s.muted,
                })
            })
            .collect::<Result<Vec<_>, BridgeError>>()?;
        let routes = AudioRoutes {
            output,
            sends,
            ..layer.audio_routes.clone()
        };
        self.commit_audio_routes(routes)
    }

    fn commit_audio_routes(&self, routes: AudioRoutes) -> Result<(), BridgeError> {
        if routes == self.item()?.audio_routes {
            return Ok(());
        }
        let proj = self.project()?;
        let proj = proj.write().map_err(|_| BridgeError::WriteFailed)?;
        proj.store
            .commit(lumit_core::ops::Op::SetLayerRoutes {
                comp: self.comp_id,
                layer: self.layer_id,
                routes,
            })
            .map_err(BridgeError::OpError)?;
        Ok(())
    }
}

fn sidechain_port(layer: &lumit_core::model::Layer, effect: Uuid) -> Option<(&'static str, u32)> {
    let instance = layer
        .effects
        .iter()
        .find(|instance| instance.id == effect)?;
    lumit_core::fx::catalogue::BUILTIN_DEFS
        .get(&instance.effect.match_name)?
        .audio_sidechain()
}
