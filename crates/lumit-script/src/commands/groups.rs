use lumit_core::anim::Property;
use lumit_core::group::order::GroupOrder;
use lumit_core::group::{GroupPosition, LayerGroup};
use lumit_core::model::Composition;
use lumit_core::ops::Op;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use super::{bad, commit, find_comp, find_layer, present};
use crate::{Host, ScriptError};

pub(super) fn find_group<'a>(
    comp: &'a Composition,
    key: &str,
) -> Result<&'a LayerGroup, ScriptError> {
    let id = Uuid::try_parse(key).ok();
    comp.groups
        .iter()
        .find(|g| Some(g.id) == id)
        .or_else(|| comp.groups.iter().find(|g| g.name == key))
        .ok_or_else(|| {
            ScriptError::NotFound(format!(
                "There is no group called \"{key}\" in {}.",
                comp.name
            ))
        })
}

pub(super) fn groups_json(comp: &Composition) -> Value {
    let spans = GroupOrder::spans(comp).unwrap_or_default();
    spans
        .iter()
        .filter_map(|span| {
            let g = comp.groups.iter().find(|g| g.id == span.id)?;
            let layers: Vec<Uuid> = comp
                .layers
                .get(span.start..span.end)
                .unwrap_or_default()
                .iter()
                .map(|l| l.id)
                .collect();
            Some(json!({
                "id": g.id,
                "name": g.name,
                "label": g.label,
                "parent": span.parent,
                "layers": layers,
                "pass_through": g.pass_through,
                "retime": g.retime,
                "effects": g.effects.len(),
            }))
        })
        .collect()
}

fn group_now(host: &dyn Host, comp: Uuid, id: Uuid) -> Result<Value, ScriptError> {
    let doc = host.store().snapshot();
    let comp = doc
        .comp(comp)
        .ok_or_else(|| ScriptError::Failed("The comp went away.".into()))?;
    groups_json(comp)
        .as_array()
        .and_then(|all| all.iter().find(|g| g["id"] == json!(id)).cloned())
        .ok_or_else(|| ScriptError::Failed("The group went away.".into()))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NewArgs {
    comp: String,
    #[serde(default)]
    layers: Vec<String>,
    #[serde(default)]
    groups: Vec<String>,
    name: Option<String>,
    #[serde(default)]
    label: u8,
}

pub(super) fn group_new(host: &dyn Host, a: NewArgs) -> Result<Value, ScriptError> {
    let store = host.store();
    let doc = store.snapshot();
    let comp = find_comp(&doc, &a.comp)?;
    let mut entries = Vec::new();
    for key in &a.layers {
        entries.push(find_layer(comp, key)?.id);
    }
    for key in &a.groups {
        entries.push(find_group(comp, key)?.id);
    }
    let order = GroupOrder::read(comp)?;
    let mut places = Vec::with_capacity(entries.len());
    for id in &entries {
        let at = order
            .position(*id)
            .ok_or_else(|| ScriptError::Failed("The comp's groups do not read.".into()))?;
        if places
            .iter()
            .any(|p: &GroupPosition| p.index == at.index && p.parent == at.parent)
        {
            return Err(bad("Name each layer and group once."));
        }
        places.push(at);
    }
    places.sort_unstable_by_key(|p| p.index);
    let together = places
        .windows(2)
        .all(|w| w[0].parent == w[1].parent && w[1].index == w[0].index + 1);
    if !together {
        return Err(bad(
            "A group holds layers and groups that sit together in the stack, in the same group.",
        ));
    }
    let position = places.first().copied().unwrap_or(GroupPosition {
        parent: None,
        index: 0,
    });
    let members = order
        .siblings(position.parent)
        .and_then(|s| s.get(position.index..position.index + places.len()))
        .map(<[Uuid]>::to_vec)
        .unwrap_or_default();
    let id = Uuid::now_v7();
    commit(
        store,
        vec![Op::GroupLayers {
            comp: comp.id,
            index: comp.groups.len(),
            group: Box::new(LayerGroup {
                id,
                name: a.name.unwrap_or_else(|| "Group".into()),
                label: a.label,
                position: Some(position),
                pass_through: true,
                retime: None,
                members,
                effects: Vec::new(),
            }),
        }],
    )?;
    group_now(host, comp.id, id)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SetArgs {
    comp: String,
    group: String,
    name: Option<String>,
    label: Option<u8>,
    pass_through: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    retime: Option<Option<Property>>,
}

pub(super) fn group_set(host: &dyn Host, a: SetArgs) -> Result<Value, ScriptError> {
    let store = host.store();
    let doc = store.snapshot();
    let comp = find_comp(&doc, &a.comp)?;
    let group = find_group(comp, &a.group)?.id;
    let mut ops = Vec::new();
    if let Some(name) = a.name {
        ops.push(Op::SetGroupName {
            comp: comp.id,
            group,
            name,
        });
    }
    if let Some(label) = a.label {
        ops.push(Op::SetGroupLabel {
            comp: comp.id,
            group,
            label,
        });
    }
    if let Some(enabled) = a.pass_through {
        ops.push(Op::SetGroupPassThrough {
            comp: comp.id,
            group,
            enabled,
        });
    }
    if let Some(retime) = a.retime {
        ops.push(Op::SetGroupRetime {
            comp: comp.id,
            group,
            retime,
        });
    }
    commit(store, ops)?;
    group_now(host, comp.id, group)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DeleteArgs {
    comp: String,
    group: String,
}

pub(super) fn group_delete(host: &dyn Host, a: DeleteArgs) -> Result<Value, ScriptError> {
    let store = host.store();
    let doc = store.snapshot();
    let comp = find_comp(&doc, &a.comp)?;
    let group = find_group(comp, &a.group)?.id;
    commit(
        store,
        vec![Op::UngroupLayers {
            comp: comp.id,
            group,
        }],
    )?;
    Ok(json!({ "deleted": true }))
}
