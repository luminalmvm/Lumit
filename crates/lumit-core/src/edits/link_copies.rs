//! What a layer moved out of its comp leaves behind.

use super::*;
use std::collections::{HashMap, HashSet};

fn links(layer: &Layer) -> impl Iterator<Item = Uuid> + '_ {
    let animators = match &layer.kind {
        LayerKind::Text { document } => document.animators.as_slice(),
        _ => &[],
    };
    layer
        .parent
        .into_iter()
        .chain(layer.matte.iter().map(|m| m.layer))
        .chain(
            picture_rows(&mut layer.clone())
                .map(|id| *id)
                .collect::<Vec<_>>(),
        )
        .chain(
            (animators.iter())
                .flat_map(lumit_core::text::TextAnimator::all_selectors)
                .filter(|s| s.kind == lumit_core::text::selector::SelectorKind::Proximity)
                .filter_map(|s| s.target),
        )
}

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
            let mut pending = layers.iter().filter(|l| here(&l.id)).collect::<Vec<_>>();
            while let Some(layer) = pending.pop() {
                for id in links(layer) {
                    if !here(&id) && required.insert(id) {
                        if let Some(target) = live.get(&id) {
                            pending.push(*target);
                        }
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
