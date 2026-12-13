use super::{EditError, Row};
use crate::model::{Composition, EffectInstance, EffectValue};
use crate::ops::Op;
use crate::sequence::Clip;
use std::collections::HashMap;
use uuid::Uuid;

pub struct Destinations(HashMap<Uuid, Uuid>);

impl Destinations {
    pub fn place(rows: &[Row], items: &mut [(usize, Clip)]) -> Self {
        let routes = Self(
            items
                .iter()
                .filter_map(|(r, clip)| {
                    let row = rows.get(*r)?;
                    row.audio_only.then_some((clip.id, row.id))
                })
                .collect(),
        );
        if !routes.0.is_empty() {
            for (_, clip) in items {
                if routes.follows(clip) {
                    routes.update(clip.stored_effects_mut());
                }
            }
        }
        routes
    }

    fn destination(&self, effect: &EffectInstance) -> Option<Uuid> {
        use crate::fx::drivers::audio_level::SOURCE_CLIP;
        let layer = *self.0.get(&effect.clip_ref("clip")?)?;
        if !matches!(
            effect.param("source"),
            Some(EffectValue::Choice(SOURCE_CLIP))
        ) {
            return None;
        }
        (effect.layer_ref("audio")? != layer).then_some(layer)
    }

    fn follows(&self, clip: &Clip) -> bool {
        clip.stored_effects()
            .any(|fx| self.destination(fx).is_some())
    }

    fn update<'a>(&self, effects: impl IntoIterator<Item = &'a mut EffectInstance>) {
        for effect in effects {
            let Some(layer) = self.destination(effect) else {
                continue;
            };
            if let Some(param) = effect.params.iter_mut().find(|p| p.id == "audio") {
                param.value = EffectValue::Layer(Some(layer));
            }
        }
    }

    fn updated(&self, effects: &[EffectInstance]) -> Option<Vec<EffectInstance>> {
        if !effects.iter().any(|fx| self.destination(fx).is_some()) {
            return None;
        }
        let mut next = effects.to_vec();
        self.update(&mut next);
        Some(next)
    }

    pub fn follow_existing(
        &self,
        comp: &Composition,
        rows: &mut [Row],
        ops: &mut Vec<Op>,
    ) -> Result<(), EditError> {
        if self.0.is_empty() {
            return Ok(());
        }
        for row in rows {
            for &i in row.clips.listeners().iter() {
                if self.follows(&row.clips[i]) {
                    if row.locked {
                        return Err(EditError::Locked(row.id));
                    }
                    self.update(row.clips[i].stored_effects_mut());
                }
            }
        }
        for source in &comp.layers {
            let original = ops.len();
            let layer = source.id;
            if let Some(effects) = self.updated(&source.effects) {
                ops.push(Op::SetLayerEffects {
                    comp: comp.id,
                    layer,
                    effects,
                });
            }
            if let Some(nodes) = self.updated(&source.graph.nodes) {
                let mut graph = source.graph.clone();
                graph.nodes = nodes;
                ops.push(Op::SetLayerGraph {
                    comp: comp.id,
                    layer,
                    graph: Box::new(graph),
                });
            }
            if ops.len() != original && source.switches.locked {
                return Err(EditError::Locked(layer));
            }
        }
        for group in &comp.groups {
            if let Some(effects) = self.updated(&group.effects) {
                ops.push(Op::SetGroupEffects {
                    comp: comp.id,
                    group: group.id,
                    effects,
                });
            }
        }
        Ok(())
    }
}
