use super::{EditError, Row};
use crate::model::{Composition, EffectInstance, EffectValue};
use crate::ops::Op;
use crate::sequence::Clip;
use crate::time::Rational;
use std::collections::HashMap;
use uuid::Uuid;

#[derive(Default)]
pub struct Destinations {
    layers: HashMap<Uuid, Uuid>,
    pieces: HashMap<Uuid, Vec<(Rational, Uuid)>>,
}

impl Destinations {
    pub fn place(rows: &[Row], items: &mut [(usize, Clip)]) -> Self {
        let routes = Self {
            layers: items
                .iter()
                .filter_map(|(r, clip)| {
                    let row = rows.get(*r)?;
                    row.audio_only.then_some((clip.id, row.id))
                })
                .collect(),
            ..Self::default()
        };
        if !routes.layers.is_empty() {
            for (_, clip) in items {
                if routes.follows(clip) {
                    routes.update(clip.place_start, clip.stored_effects_mut());
                }
            }
        }
        routes
    }

    pub(in crate::sequence) fn divided(
        rows: &[Row],
        divided: &HashMap<Uuid, HashMap<Uuid, Uuid>>,
    ) -> Self {
        let mut routes = Self::default();
        for row in rows {
            let Some(parents) = divided.get(&row.id) else {
                continue;
            };
            for clip in &row.clips {
                let mut id = clip.id;
                while let Some(&parent) = parents.get(&id) {
                    routes
                        .pieces
                        .entry(parent)
                        .or_default()
                        .push((clip.place_start, clip.id));
                    id = parent;
                }
            }
        }
        for pieces in routes.pieces.values_mut() {
            pieces.sort_unstable();
        }
        routes
    }

    fn destination(&self, effect: &EffectInstance, start: Rational) -> Option<(Uuid, Uuid)> {
        use crate::fx::drivers::audio_level::SOURCE_CLIP;
        let cue = effect.clip_ref("clip")?;
        if !matches!(
            effect.param("source"),
            Some(EffectValue::Choice(SOURCE_CLIP))
        ) {
            return None;
        }
        let layer = effect.layer_ref("audio")?;
        let piece = self
            .pieces
            .get(&cue)
            .and_then(|pieces| {
                let at = pieces.partition_point(|(time, _)| *time <= start);
                pieces.get(at.saturating_sub(1)).map(|&(_, id)| id)
            })
            .unwrap_or(cue);
        let row = self.layers.get(&cue).copied().unwrap_or(layer);
        ((row, piece) != (layer, cue)).then_some((row, piece))
    }

    fn follows(&self, clip: &Clip) -> bool {
        clip.stored_effects()
            .any(|fx| self.destination(fx, clip.place_start).is_some())
    }

    fn update<'a>(
        &self,
        start: Rational,
        effects: impl IntoIterator<Item = &'a mut EffectInstance>,
    ) {
        for effect in effects {
            let Some((layer, cue)) = self.destination(effect, start) else {
                continue;
            };
            for param in &mut effect.params {
                match param.id.as_str() {
                    "audio" => param.value = EffectValue::Layer(Some(layer)),
                    "clip" => param.value = EffectValue::Clip(Some(cue)),
                    _ => {}
                }
            }
        }
    }

    fn updated(&self, start: Rational, effects: &[EffectInstance]) -> Option<Vec<EffectInstance>> {
        if !effects
            .iter()
            .any(|fx| self.destination(fx, start).is_some())
        {
            return None;
        }
        let mut next = effects.to_vec();
        self.update(start, &mut next);
        Some(next)
    }

    pub fn follow_existing(
        &self,
        comp: &Composition,
        rows: &mut [Row],
        ops: &mut Vec<Op>,
    ) -> Result<(), EditError> {
        if self.layers.is_empty() && self.pieces.is_empty() {
            return Ok(());
        }
        for row in rows {
            for &i in row.clips.listeners().iter() {
                if self.follows(&row.clips[i]) {
                    if row.locked {
                        return Err(EditError::Locked(row.id));
                    }
                    let clip = &mut row.clips[i];
                    self.update(clip.place_start, clip.stored_effects_mut());
                }
            }
        }
        for op in ops.iter_mut() {
            if let Op::AddLayer {
                comp: owner, layer, ..
            } = op
            {
                if *owner == comp.id {
                    self.update(layer.in_point.0, layer.stored_effects_mut());
                }
            }
        }
        for source in &comp.layers {
            let original = ops.len();
            let layer = source.id;
            if let Some(effects) = self.updated(source.in_point.0, &source.effects) {
                ops.push(Op::SetLayerEffects {
                    comp: comp.id,
                    layer,
                    effects,
                });
            }
            if let Some(nodes) = self.updated(source.in_point.0, &source.graph.nodes) {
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
            if let Some(effects) = self.updated(Rational::ZERO, &group.effects) {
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
