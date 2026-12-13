//! What a layer moved out of its comp leaves behind.

use super::*;
use std::collections::{HashMap, HashSet};

impl LinkCopies {
    pub fn is_empty(&self) -> bool {
        self.inside.is_empty() && self.outside.is_empty()
    }

    pub(super) fn across(layers: &[Layer], moving: &[Uuid]) -> Self {
        let live: HashMap<_, _> = layers.iter().map(|layer| (layer.id, layer)).collect();
        let moving: HashSet<_> = moving.iter().copied().collect();
        let side = |inside: bool| {
            let here = |id: &Uuid| moving.contains(id) == inside;
            let mut required = HashSet::new();
            for layer in layers.iter().filter(|l| here(&l.id)) {
                for target in layer
                    .parent
                    .into_iter()
                    .chain(layer.matte.iter().map(|m| m.layer))
                {
                    let mut next = Some(target);
                    while let Some(id) = next {
                        if here(&id) || !required.insert(id) {
                            break;
                        }
                        next = live.get(&id).and_then(|l| l.parent);
                    }
                }
            }
            let originals: Vec<_> = layers.iter().filter(|l| required.contains(&l.id)).collect();
            let mut copies = identity::layers(&originals);
            let mut ids = HashMap::with_capacity(copies.len());
            for (original, copy) in originals.iter().zip(&mut copies) {
                ids.insert(original.id, copy.id);
                copy.switches.visible = false;
                copy.switches.audible = false;
                copy.switches.solo = false;
                copy.matte = None;
                copy.audio_routes = Default::default();
                copy.duck = None;
            }
            (copies, ids)
        };
        let (inside, inside_ids) = side(true);
        let (outside, outside_ids) = side(false);
        Self {
            inside,
            inside_ids,
            outside,
            outside_ids,
        }
    }
}
