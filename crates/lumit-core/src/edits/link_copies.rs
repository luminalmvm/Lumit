//! What a layer moved out of its comp leaves behind.

use super::*;
use std::collections::{HashMap, HashSet};

pub(super) fn each_read(layer: &mut Layer, mut read: impl FnMut(&mut Uuid)) {
    fn rows<'a>(
        effects: impl Iterator<Item = &'a mut EffectInstance>,
        read: &mut impl FnMut(&mut Uuid),
    ) {
        for param in effects.flat_map(|e| &mut e.params) {
            if let EffectValue::Layer(Some(id)) | EffectValue::Clip(Some(id)) = &mut param.value {
                read(id);
            }
        }
    }
    rows(layer.stored_effects_mut(), &mut read);
    lumit_core::reactions::retime::relink_layer(layer, &mut |value| {
        if let EffectValue::Layer(Some(id)) | EffectValue::Clip(Some(id)) = value {
            read(id);
        }
    });
    if let Some(matte) = &mut layer.matte {
        read(&mut matte.layer);
    }
    match &mut layer.kind {
        LayerKind::Light { light } => {
            let e = &mut light.environment;
            let sources = e.source.iter_mut().chain(&mut e.background_source);
            sources.for_each(read);
        }
        LayerKind::Camera { solve_link, .. } => solve_link.iter_mut().for_each(read),
        LayerKind::Sequence { clips } => {
            for clip in clips {
                rows(clip.stored_effects_mut(), &mut read);
            }
        }
        LayerKind::Text { document } => {
            for a in &mut document.animators {
                std::iter::once(&mut a.selector)
                    .chain(&mut a.selectors)
                    .filter(|s| s.kind == lumit_core::text::selector::SelectorKind::Proximity)
                    .filter_map(|s| s.target.as_mut())
                    .for_each(&mut read);
            }
        }
        _ => {}
    }
}

fn links(layer: &Layer) -> Vec<Uuid> {
    let mut found: Vec<_> = layer.parent.into_iter().collect();
    each_read(&mut layer.clone(), |id| found.push(*id));
    found
}

pub(super) fn clips(layer: &Layer) -> &[lumit_core::sequence::Clip] {
    match &layer.kind {
        LayerKind::Sequence { clips } => clips,
        _ => &[],
    }
}

impl LinkCopies {
    pub fn is_empty(&self) -> bool {
        self.inside.is_empty() && self.outside.is_empty()
    }

    pub(super) fn across(layers: &[Layer], moving: &[Uuid]) -> Self {
        let live: HashMap<_, _> = layers
            .iter()
            .flat_map(|l| std::iter::once((l.id, l)).chain(clips(l).iter().map(move |c| (c.id, l))))
            .collect();
        let moving: HashSet<_> = moving.iter().copied().collect();
        let side = |inside: bool| {
            let here = |id: &Uuid| moving.contains(id) == inside;
            let mut required = HashSet::new();
            let mut pending = layers.iter().filter(|l| here(&l.id)).collect::<Vec<_>>();
            while let Some(layer) = pending.pop() {
                for id in links(layer) {
                    let target = live.get(&id).filter(|l| !here(&l.id));
                    pending.extend(target.filter(|l| required.insert(l.id)));
                }
            }
            let originals: Vec<_> = layers.iter().filter(|l| required.contains(&l.id)).collect();
            let mut copies = identity::twins(&originals);
            let mut ids = HashMap::with_capacity(copies.len());
            for (original, copy) in originals.iter().zip(&mut copies) {
                ids.insert(original.id, copy.id);
                let pairs = clips(original).iter().zip(clips(copy));
                ids.extend(pairs.map(|(from, to)| (from.id, to.id)));
                copy.switches.visible = false;
                copy.switches.audible = false;
                copy.switches.solo = false;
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
