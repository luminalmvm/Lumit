use flutter_rust_bridge::frb;
use lumit_core::fx::effects::particulate::systems;
use lumit_core::model::EffectInstance;
use uuid::Uuid;

use crate::api::{
    layer::{InstanceHome, LayerReference},
    BridgeError,
};

fn rows_where(wanted: fn(&str) -> bool) -> Vec<String> {
    lumit_core::fx::builtins::schema("particulate")
        .map(|s| {
            s.params
                .iter()
                .filter(|p| wanted(p.id))
                .map(|p| p.id.to_owned())
                .collect()
        })
        .unwrap_or_default()
}

#[frb(sync)]
#[must_use]
pub fn particulate_shared_rows() -> Vec<String> {
    rows_where(systems::shared)
}

#[frb(sync)]
#[must_use]
pub fn particulate_air_rows() -> Vec<String> {
    rows_where(systems::air)
}

impl LayerReference {
    pub(crate) fn systems_from(
        &self,
        text: &str,
        at_frame: i64,
    ) -> Result<Vec<EffectInstance>, BridgeError> {
        let preset = lumit_core::preset::from_json(text).map_err(|_| BridgeError::InvalidPreset)?;
        let mut fresh: Vec<_> = lumit_core::preset::instantiated(&preset)
            .into_iter()
            .filter(|e| e.effect.match_name == "particulate")
            .collect();
        self.migrate_in(&mut fresh, &|_, _| false)?;
        let comp = self.composition()?;
        let layer = self.item()?;
        let own = lumit_text::seed::seed_size(&*self.document()?, &comp, &layer);
        lumit_core::fx::particle_presets::fit(text, &mut fresh, (comp.width, comp.height), own);
        let home = self
            .graph_clip
            .map_or(InstanceHome::Effects, InstanceHome::Clip);
        let at = self.own_time(&home, at_frame)?;
        let first = lumit_core::preset::first_key_time(&fresh);
        let delta = at
            .checked_sub(first.unwrap_or(lumit_core::time::Rational::ZERO))
            .map_err(|_| BridgeError::InvalidTime)?;
        lumit_core::preset::shift_keys(&mut fresh, delta);
        lumit_core::fx::particle_presets::start_at(&mut fresh, delta.to_f64());
        lumit_core::scene_layer::suit(&layer, &mut fresh, false);
        Ok(fresh)
    }

    #[frb(sync)]
    pub fn add_systems(
        &self,
        head: Uuid,
        text: Option<String>,
        at_frame: i64,
    ) -> Result<(), BridgeError> {
        let fresh = match text {
            Some(text) => self.systems_from(&text, at_frame)?,
            None => {
                let (w, h) = lumit_text::seed::seed_size(
                    &*self.document()?,
                    &*self.composition()?,
                    &self.item()?,
                );
                let fresh = lumit_core::fx::builtins::instantiate_for_raster(
                    "particulate",
                    f64::from(w),
                    f64::from(h),
                );
                vec![fresh.ok_or(BridgeError::UnknownEffectName)?]
            }
        };
        self.with_stack_of(head, move |effects| {
            (systems::add(effects, head, fresh) > 0)
                .then_some(())
                .ok_or(BridgeError::InvalidEffect)
        })
    }

    #[frb(sync)]
    pub fn duplicate_system(&self, effect: Uuid) -> Result<(), BridgeError> {
        self.with_stack_of(effect, move |effects| {
            systems::duplicate(effects, effect)
                .map(|_| ())
                .ok_or(BridgeError::InvalidEffect)
        })
    }

    #[frb(sync)]
    pub fn remove_system(&self, effect: Uuid) -> Result<(), BridgeError> {
        self.with_stack_of(effect, move |effects| {
            systems::remove_system(effects, effect)
                .then_some(())
                .ok_or(BridgeError::InvalidEffect)
        })
    }

    #[frb(sync)]
    pub fn restore_systems(
        &self,
        current: Vec<Uuid>,
        systems: Vec<crate::api::effect::BridgeEffectInstance>,
    ) -> Result<(), BridgeError> {
        let kept: Vec<EffectInstance> = systems
            .iter()
            .map(crate::api::effect::BridgeEffectInstance::get_effects)
            .collect();
        let first = current.first().copied().ok_or(BridgeError::InvalidEffect)?;
        self.with_stack_of(first, move |effects| {
            let at = effects
                .iter()
                .position(|e| current.contains(&e.id))
                .ok_or(BridgeError::InvalidEffect)?;
            effects.retain(|e| !current.contains(&e.id));
            let at = at.min(effects.len());
            effects.splice(at..at, kept);
            Ok(())
        })
    }

    #[frb(sync)]
    pub fn move_system(&self, effect: Uuid, to: u32) -> Result<(), BridgeError> {
        self.with_stack_of(effect, move |effects| {
            systems::move_system(effects, effect, to as usize)
                .then_some(())
                .ok_or(BridgeError::InvalidEffect)
        })
    }

    #[frb(sync)]
    pub fn get_model_box_owners(&self, at_frame: i64) -> Result<Vec<Uuid>, BridgeError> {
        let doc = self.snapshot()?;
        let frame = self.own_frame(&doc, at_frame);
        Ok(lumit_render::sim::phys_box::owners(
            &doc,
            self.comp_id,
            self.layer_id,
            frame,
        ))
    }
}
