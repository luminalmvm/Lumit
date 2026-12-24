use std::ops::Range;

use uuid::Uuid;

use crate::model::{EffectInstance, EffectParam, EffectValue};

pub const MOST: usize = 8;

const NAME: &str = "particulate";
pub(super) const PART_OF: &str = "part_of";
const IN_AIR: &str = "atmosphere_shared";

const SCENE: &[&str] = &[
    "bake",
    "cancel",
    "floor_on",
    "floor_height",
    "surface",
    "puddles",
    "surface_size",
    "surface_sets",
    "invert_surface",
    "surface_black",
    "surface_white",
    "surface_in_floor_glow",
    "simulation_speed",
    "real_time_blur",
    "shutter_offset",
    "blur_quality",
    "adaptive_steps",
    "pixels_per_metre",
    "composite_on_original",
    "mix",
    "blend",
    "matte",
    "matte_invert",
    "matte_channel",
];

#[must_use]
pub fn part_of(e: &EffectInstance) -> Option<Uuid> {
    e.extra.get(PART_OF)?.as_str()?.parse().ok()
}

pub fn set_part_of(e: &mut EffectInstance, head: Option<Uuid>) {
    match head {
        Some(id) => {
            e.extra
                .insert(PART_OF.into(), serde_json::Value::String(id.to_string()));
        }
        None => {
            e.extra.remove(PART_OF);
        }
    }
}

#[must_use]
pub fn shared(id: &str) -> bool {
    SCENE.contains(&id)
        || super::rows::PARTICULATE_GROUPS
            .iter()
            .take_while(|g| g.label.is_empty())
            .any(|g| g.params.contains(&id))
        || super::rows_lens::LENS_ROWS.contains(&id)
}

#[must_use]
pub fn air(id: &str) -> bool {
    id != IN_AIR && super::rows_atmosphere::ATMOSPHERE_ROWS.contains(&id)
}

fn in_air(e: &EffectInstance) -> bool {
    matches!(e.param(IN_AIR), Some(EffectValue::Bool(true)))
}

fn take_shared(from: &EffectInstance, to: &mut EffectInstance, with_air: bool) {
    let wanted = |id: &str| shared(id) || (with_air && air(id));
    to.params.retain(|p| !wanted(&p.id));
    to.params
        .extend(from.params.iter().filter(|p| wanted(&p.id)).cloned());
}

pub fn set_bool(e: &mut EffectInstance, id: &str, on: bool) {
    match e.params.iter_mut().find(|p| p.id == id) {
        Some(p) => p.value = EffectValue::Bool(on),
        None => e.params.push(EffectParam {
            id: id.into(),
            value: EffectValue::Bool(on),
            seed_keys: None,
            extra: serde_json::Map::new(),
        }),
    }
}

pub fn settle(effects: &mut [EffectInstance]) {
    let mut head: Option<usize> = None;
    for i in 0..effects.len() {
        let (above, rest) = effects.split_at_mut(i);
        let Some(e) = rest.first_mut() else {
            continue;
        };
        let particulate = e.effect.match_name == NAME;
        if part_of(e).is_none() {
            head = particulate.then_some(i);
            continue;
        }
        let Some(h) = head.filter(|_| particulate).and_then(|h| above.get(h)) else {
            set_part_of(e, None);
            head = particulate.then_some(i);
            continue;
        };
        set_part_of(e, Some(h.id));
        let with_air = in_air(e);
        take_shared(h, e, with_air);
        set_bool(e, "composite_on_original", true);
    }
}

#[must_use]
pub fn settled(layer: &crate::model::Layer) -> crate::model::Layer {
    let mut layer = layer.clone();
    settle(&mut layer.effects);
    layer
}

#[must_use]
pub fn block(effects: &[EffectInstance], at: usize) -> Range<usize> {
    let member = |k: usize| effects.get(k).and_then(part_of).is_some();
    let mut start = at;
    while start > 0 && member(start) {
        start -= 1;
    }
    let mut end = start + 1;
    while member(end) {
        end += 1;
    }
    start..end.min(effects.len().max(start + 1))
}

#[must_use]
pub fn with_members(effects: &[EffectInstance], ids: &[Uuid]) -> Vec<Uuid> {
    effects
        .iter()
        .filter(|e| ids.contains(&e.id) || part_of(e).is_some_and(|h| ids.contains(&h)))
        .map(|e| e.id)
        .collect()
}

pub fn remove(effects: &mut Vec<EffectInstance>, id: Uuid) -> bool {
    let Some(at) = effects.iter().position(|e| e.id == id) else {
        return false;
    };
    let b = block(effects, at);
    if at == b.start {
        effects.drain(b);
    } else {
        effects.remove(at);
    }
    true
}

pub fn reorder(effects: &mut Vec<EffectInstance>, id: Uuid, to: usize) -> bool {
    let Some(from) = effects.iter().position(|e| e.id == id) else {
        return false;
    };
    let b = block(effects, from);
    if from != b.start {
        let to = to.clamp(b.start + 1, b.end - 1);
        let e = effects.remove(from);
        effects.insert(to, e);
        return true;
    }
    let to = to.min(effects.len().saturating_sub(1));
    if b.contains(&to) {
        return true;
    }
    let Some(anchor) = effects.get(to).map(|e| e.id) else {
        return false;
    };
    let down = to > from;
    let moved: Vec<_> = effects.drain(b).collect();
    let Some(a) = effects.iter().position(|e| e.id == anchor) else {
        return false;
    };
    let ab = block(effects, a);
    let at = if down { ab.end } else { ab.start };
    effects.splice(at..at, moved);
    true
}

pub fn add(effects: &mut Vec<EffectInstance>, head: Uuid, fresh: Vec<EffectInstance>) -> usize {
    let Some(at) = effects.iter().position(|e| e.id == head) else {
        return 0;
    };
    let b = block(effects, at);
    let room = MOST.saturating_sub(b.len());
    let mut added: Vec<_> = fresh.into_iter().take(room).collect();
    for e in &mut added {
        set_part_of(e, Some(head));
    }
    let n = added.len();
    effects.splice(b.end..b.end, added);
    settle(effects);
    n
}

pub fn duplicate(effects: &mut Vec<EffectInstance>, id: Uuid) -> Option<Uuid> {
    let at = effects.iter().position(|e| e.id == id)?;
    let b = block(effects, at);
    if b.len() >= MOST || effects.get(at)?.effect.match_name != NAME {
        return None;
    }
    let head = effects.get(b.start)?.id;
    let mut copy = effects.get(at)?.clone();
    copy.id = Uuid::now_v7();
    if let Some(EffectValue::Seed(seed)) = copy
        .params
        .iter_mut()
        .find(|p| p.id == "seed")
        .map(|p| &mut p.value)
    {
        *seed = seed.wrapping_add(1);
    }
    if at == b.start {
        set_bool(&mut copy, IN_AIR, true);
    }
    if let Some(name) = copy.custom_name.as_deref() {
        let taken: Vec<String> = effects
            .get(b)
            .unwrap_or_default()
            .iter()
            .filter_map(|e| e.custom_name.as_deref().map(str::to_lowercase))
            .collect();
        if let Some(free) = crate::fx::names::free_name(name, &taken) {
            copy.custom_name = Some(free);
        }
    }
    set_part_of(&mut copy, Some(head));
    let made = copy.id;
    effects.insert(at + 1, copy);
    settle(effects);
    Some(made)
}

pub fn remove_system(effects: &mut Vec<EffectInstance>, id: Uuid) -> bool {
    let Some(at) = effects.iter().position(|e| e.id == id) else {
        return false;
    };
    let b = block(effects, at);
    if at == b.start && b.len() > 1 {
        promote(effects, b.start, b.start + 1);
    }
    effects.remove(at);
    settle(effects);
    true
}

pub fn move_system(effects: &mut Vec<EffectInstance>, id: Uuid, to: usize) -> bool {
    let Some(at) = effects.iter().position(|e| e.id == id) else {
        return false;
    };
    let b = block(effects, at);
    let to = b.start + to.min(b.len() - 1);
    if to == at {
        return true;
    }
    if to == b.start || at == b.start {
        let next = if at == b.start { b.start + 1 } else { at };
        promote(effects, b.start, next);
    }
    let e = effects.remove(at);
    effects.insert(to, e);
    settle(effects);
    true
}

fn promote(effects: &mut [EffectInstance], head: usize, next: usize) {
    let Some(old) = effects.get(head).cloned() else {
        return;
    };
    let Some(new) = effects.get_mut(next) else {
        return;
    };
    let with_air = in_air(new);
    take_shared(&old, new, with_air);
    set_part_of(new, None);
    let new_id = new.id;
    if let Some(old) = effects.get_mut(head) {
        set_part_of(old, Some(new_id));
        set_bool(old, IN_AIR, true);
    }
}

#[must_use]
pub fn taken(effects: &[EffectInstance], found: EffectInstance) -> Vec<EffectInstance> {
    let ids = with_members(effects, &[found.id]);
    let mut taken: Vec<_> = (effects.iter())
        .filter(|e| ids.len() > 1 && ids.contains(&e.id))
        .cloned()
        .collect();
    if taken.is_empty() {
        taken.push(found);
    }
    detach(&mut taken);
    taken
}

pub fn detach(taken: &mut [EffectInstance]) {
    let ids: Vec<Uuid> = taken.iter().map(|e| e.id).collect();
    for e in taken {
        if part_of(e).is_some_and(|h| !ids.contains(&h)) {
            set_part_of(e, None);
        }
    }
}

pub fn name_copies(stack: &[EffectInstance], copies: &mut [EffectInstance]) {
    let kept: Vec<_> = copies
        .iter()
        .map(|e| part_of(e).map(|_| e.custom_name.clone()))
        .collect();
    crate::fx::names::name_copies(stack, copies);
    for (e, name) in copies.iter_mut().zip(kept) {
        if let Some(name) = name {
            e.custom_name = name;
        }
    }
}

#[must_use]
pub fn one_effect(effects: &[EffectInstance]) -> bool {
    effects.len() > 1
        && effects.first().is_some_and(|h| part_of(h).is_none())
        && effects.iter().skip(1).all(|e| part_of(e).is_some())
}

pub fn replace(effects: &mut Vec<EffectInstance>, id: Uuid, systems: Vec<EffectInstance>) -> bool {
    let Some(at) = effects.iter().position(|e| e.id == id) else {
        return false;
    };
    let b = block(effects, at);
    let mut systems = systems.into_iter().take(MOST);
    let (Some(first), Some(head)) = (systems.next(), effects.get_mut(b.start)) else {
        return false;
    };
    head.params = first.params;
    head.linked_pairs = first.linked_pairs;
    head.plugin_state = first.plugin_state;
    head.sample_temporally = first.sample_temporally;
    let head = head.id;
    let rest: Vec<_> = systems
        .map(|mut e| {
            set_part_of(&mut e, Some(head));
            e
        })
        .collect();
    effects.splice(b.start + 1..b.end, rest);
    settle(effects);
    true
}
