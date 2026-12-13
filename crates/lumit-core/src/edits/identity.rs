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
