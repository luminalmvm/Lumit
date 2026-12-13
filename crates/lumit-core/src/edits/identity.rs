use serde_json::Value;
use std::collections::HashMap;

fn collect(value: &Value, fresh: &mut HashMap<String, String>) {
    match value {
        Value::Object(fields) => {
            let links = fields.contains_key("place_start") && fields.contains_key("place_duration");
            for key in ["id", "group", "link"] {
                if key != "id" && !links {
                    continue;
                }
                let Some(Value::String(id)) = fields.get(key) else {
                    continue;
                };
                if Uuid::try_parse(id).is_ok() {
                    fresh
                        .entry(id.clone())
                        .or_insert_with(|| Uuid::now_v7().to_string());
                }
            }

            let kept = |(k, _): &(&String, &Value)| k.as_str() != "speakers";
            fields
                .iter()
                .filter(kept)
                .for_each(|(_, v)| collect(v, fresh));
        }
        Value::Array(list) => list.iter().for_each(|v| collect(v, fresh)),
        _ => {}
    }
}

fn repoint(value: &mut Value, fresh: &HashMap<String, String>) {
    match value {
        Value::String(s) => {
            if let Some(id) = fresh.get(s.as_str()) {
                s.clone_from(id);
            } else if let Some((name, socket)) = s.split_once('/') {
                let (kind, id) = name.split_once(':').unwrap_or(("", name));
                if let Some(new) = fresh.get(id) {
                    *s = if kind.is_empty() {
                        format!("{new}/{socket}")
                    } else {
                        format!("{kind}:{new}/{socket}")
                    };
                }
            }
        }
        Value::Object(fields) => {
            *fields = std::mem::take(fields)
                .into_iter()
                .map(|(k, mut v)| {
                    if !matches!(
                        k.as_str(),
                        "text" | "name" | "comment" | "notes" | "speakers"
                    ) {
                        repoint(&mut v, fresh);
                    }
                    (fresh.get(&k).cloned().unwrap_or(k), v)
                })
                .collect();
        }
        Value::Array(list) => list.iter_mut().for_each(|v| repoint(v, fresh)),
        _ => {}
    }
}

use crate::model::{Composition, Layer};
use uuid::Uuid;

pub type Remap = HashMap<Uuid, Uuid>;

fn addressed(layer: &Layer, fresh: &mut HashMap<String, String>) -> Option<()> {
    use crate::fx::effects::template::offered_id;
    use crate::model::LayerKind;
    use crate::model_material::material_id;
    use crate::model_part::{node_of, part_id, playback_id};

    let owner = layer.id;
    let copy = Uuid::try_parse(fresh.get(&owner.to_string())?).ok()?;
    let mut address = |old: Uuid, new: Uuid| {
        fresh.insert(old.to_string(), new.to_string());
    };
    match &layer.kind {
        LayerKind::Precomp { .. } => address(offered_id(owner), offered_id(copy)),
        LayerKind::Model { settings, .. } => {
            address(playback_id(owner), playback_id(copy));
            for slot in 0..settings.materials.len() {
                address(material_id(owner, slot), material_id(copy, slot));
            }
            for part in &settings.parts {
                if let Some(node) = node_of(owner, part.id) {
                    address(part.id, part_id(copy, node));
                }
            }
        }
        _ if crate::extrude::takes_geometry(layer) => {
            let faces = if matches!(layer.kind, LayerKind::Mesh { .. }) {
                1
            } else {
                crate::extrude::FACES.len()
            };
            for slot in 0..=faces {
                address(material_id(owner, slot), material_id(copy, slot));
            }
        }
        _ => {}
    }
    Some(())
}

pub(super) fn compositions(comps: &mut [Composition]) -> Option<Remap> {
    let values: Vec<Value> = comps
        .iter()
        .map(serde_json::to_value)
        .collect::<Result<_, _>>()
        .ok()?;
    let mut fresh = HashMap::new();
    values.iter().for_each(|v| collect(v, &mut fresh));
    for comp in comps.iter() {
        fresh.remove(&comp.id.to_string());
        for layer in &comp.layers {
            addressed(layer, &mut fresh)?;
        }
    }
    for (comp, mut value) in comps.iter_mut().zip(values) {
        repoint(&mut value, &fresh);
        *comp = serde_json::from_value(value).ok()?;
    }
    fresh
        .into_iter()
        .map(|(a, b)| Some((Uuid::try_parse(&a).ok()?, Uuid::try_parse(&b).ok()?)))
        .collect()
}

pub fn layer(original: &Layer) -> Option<Layer> {
    layers(&[original])?.pop()
}

pub fn layers(originals: &[&Layer]) -> Option<Vec<Layer>> {
    let mut value = serde_json::to_value(originals).ok()?;
    let mut fresh = HashMap::new();
    collect(&value, &mut fresh);
    for layer in originals {
        addressed(layer, &mut fresh)?;
    }
    repoint(&mut value, &fresh);
    serde_json::from_value(value).ok()
}

pub fn clips<'a>(clips: impl Iterator<Item = &'a mut crate::sequence::Clip>) {
    let mut links = HashMap::new();
    let mut groups = HashMap::new();
    for clip in clips {
        clip.renew();
        clip.link = clip
            .link
            .map(|id| *links.entry(id).or_insert_with(Uuid::now_v7));
        clip.group = clip
            .group
            .map(|id| *groups.entry(id).or_insert_with(Uuid::now_v7));
    }
}
