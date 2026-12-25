use std::collections::HashMap;

use uuid::Uuid;

use super::{order::GroupOrder, LayerGroup};
use crate::anim::{Animation, Property};
use crate::model::{Composition, Layer};

#[derive(Default)]
pub struct GroupClocks<'a> {
    layers: HashMap<Uuid, Vec<&'a LayerGroup>>,
}

impl<'a> GroupClocks<'a> {
    pub fn new(comp: &'a Composition) -> Self {
        let retimed: HashMap<_, _> = comp
            .groups
            .iter()
            .filter(|group| active(group))
            .map(|group| (group.id, group))
            .collect();
        let mut clocks = Self::default();
        if retimed.is_empty() {
            return clocks;
        }
        for span in GroupOrder::spans(comp).unwrap_or_default() {
            if let Some(&group) = retimed.get(&span.id) {
                for layer in comp.layers.get(span.start..span.end).unwrap_or_default() {
                    clocks.layers.entry(layer.id).or_default().push(group);
                }
            }
        }
        clocks
    }

    pub fn groups(&self, layer: Uuid) -> &[&'a LayerGroup] {
        self.layers.get(&layer).map_or(&[], Vec::as_slice)
    }

    pub fn comp_time(&self, layer: Uuid, time: f64) -> f64 {
        self.groups(layer)
            .iter()
            .filter_map(|group| group.retime.as_ref())
            .fold(time, |time, curve| curve.value_at(time))
    }

    pub fn local_time(&self, layer: &Layer, time: f64) -> f64 {
        crate::time::layer_time(self.comp_time(layer.id, time), layer.start_offset.0)
    }

    pub fn in_span(&self, layer: &Layer, time: f64) -> bool {
        layer.occupies_time(self.comp_time(layer.id, time))
    }
}

pub fn active(group: &LayerGroup) -> bool {
    group
        .retime
        .as_ref()
        .is_some_and(|curve| !Layer::is_identity_retime(curve))
}

pub(crate) fn valid(curve: &Property) -> bool {
    valid_animation(&curve.animation)
}

fn valid_animation(animation: &Animation) -> bool {
    match animation {
        Animation::Layered(stack) => valid_animation(&stack.base) && stack.lanes.iter()
            .all(|lane| valid_animation(&lane.value) && valid_animation(&lane.weight)),
        Animation::Static(value) => value.is_finite(),
        Animation::Keyframed(keys) => {
            !keys.is_empty()
                && keys.iter().all(|key| key.value.is_finite())
                && keys.windows(2).all(|pair| pair[0].time < pair[1].time)
        }
        Animation::Expression(_) => false,
    }
}
