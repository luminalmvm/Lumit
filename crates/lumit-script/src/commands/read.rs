use lumit_core::model::{Document, ProjectItem};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use super::comps::CompArgs;
use super::items::{folder_of, folders_of, item_json, kind_of};
use super::layers::LayerArgs;
use super::{comp_json, find_comp, find_layer, layer_json, parse, present};
use crate::{Host, ScriptError};

pub(crate) fn run(host: &dyn Host, what: &str, args: Value) -> Result<Value, ScriptError> {
    match what {
        "comp" => comp(host, parse(args)?),
        "layer" => layer(host, parse(args)?),
        "layer_at" => layer_at(host, parse(args)?),
        "layer_named" => layer_named(host, parse(args)?),
        "items" => items(host, parse(args)?),
        "item_at" => item_at(host, parse(args)?),
        "item" => item(host, parse(args)?),
        _ => Err(ScriptError::UnknownCommand(what.to_owned())),
    }
}

fn comp(host: &dyn Host, a: CompArgs) -> Result<Value, ScriptError> {
    let doc = host.store().snapshot();
    Ok(comp_json(find_comp(&doc, &a.comp)?))
}

fn layer(host: &dyn Host, a: LayerArgs) -> Result<Value, ScriptError> {
    let doc = host.store().snapshot();
    let comp = find_comp(&doc, &a.comp)?;
    Ok(layer_json(comp, find_layer(comp, &a.layer)?))
}

#[derive(Deserialize)]
struct LayerAtArgs {
    comp: String,
    at: Value,
}

fn layer_at(host: &dyn Host, a: LayerAtArgs) -> Result<Value, ScriptError> {
    let doc = host.store().snapshot();
    let comp = find_comp(&doc, &a.comp)?;
    let found = place(&a.at).and_then(|n| comp.layers.get(n));
    Ok(json!(found.map(|l| l.id)))
}

#[derive(Deserialize)]
struct LayerNamedArgs {
    comp: String,
    name: Option<String>,
}

fn layer_named(host: &dyn Host, a: LayerNamedArgs) -> Result<Value, ScriptError> {
    let doc = host.store().snapshot();
    let comp = find_comp(&doc, &a.comp)?;
    let found = a
        .name
        .and_then(|name| comp.layers.iter().find(|l| l.name == name));
    Ok(json!(found.map(|l| l.id)))
}

#[derive(Deserialize)]
struct ItemsArgs {
    #[serde(default, deserialize_with = "present")]
    folder: Option<Option<Uuid>>,
}

fn items(host: &dyn Host, a: ItemsArgs) -> Result<Value, ScriptError> {
    let doc = host.store().snapshot();
    Ok(json!(within(&doc, a.folder).len()))
}

#[derive(Deserialize)]
struct ItemAtArgs {
    #[serde(default, deserialize_with = "present")]
    folder: Option<Option<Uuid>>,
    at: Value,
}

fn item_at(host: &dyn Host, a: ItemAtArgs) -> Result<Value, ScriptError> {
    let doc = host.store().snapshot();
    let items = within(&doc, a.folder);
    let found = place(&a.at).and_then(|n| items.get(n));
    let answer = found.map(|i| json!({ "id": i.id(), "kind": kind_of(i) }));
    Ok(answer.unwrap_or_default())
}

#[derive(Deserialize)]
struct ItemArgs {
    #[serde(default)]
    item: Value,
    #[serde(default)]
    media: bool,
}

fn item(host: &dyn Host, a: ItemArgs) -> Result<Value, ScriptError> {
    let doc = host.store().snapshot();
    let found = a
        .item
        .as_str()
        .and_then(|id| Uuid::try_parse(id).ok())
        .and_then(|id| doc.item(id));
    let media = a.media.then_some(host);
    let answer = found.map(|i| item_json(media, &doc, i, folder_of(&doc, i.id())));
    Ok(answer.unwrap_or_default())
}

fn within(doc: &Document, folder: Option<Option<Uuid>>) -> Vec<&ProjectItem> {
    let Some(folder) = folder else {
        return doc.items.iter().collect();
    };
    let folders = folders_of(doc);
    doc.items
        .iter()
        .filter(|i| folders.get(&i.id()).copied() == folder)
        .collect()
}

fn place(at: &Value) -> Option<usize> {
    usize::try_from(at.as_u64()?).ok()
}
