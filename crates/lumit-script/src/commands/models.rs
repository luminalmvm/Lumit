use lumit_core::model::{EffectInstance, LayerKind};
use lumit_core::ops::Op;
use serde::Deserialize;
use serde_json::{json, Value};

use super::effects::{effect_json, set_param, Change, Which};
use super::keys::KeyArgs;
use super::{bad, commit, find_comp, find_footage, find_layer};
use crate::{Host, ModelFile, ScriptError};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct InfoArgs {
    item: String,
}

pub(super) fn model_info(host: &dyn Host, a: InfoArgs) -> Result<Value, ScriptError> {
    let doc = host.store().snapshot();
    let file = host.model_file(find_footage(&doc, &a.item)?)?;
    Ok(info_json(&file))
}

fn info_json(file: &ModelFile) -> Value {
    json!({
        "materials": file.materials.iter().enumerate().map(|(index, name)| json!({ "index": index, "name": name })).collect::<Vec<_>>(),
        "parts": file.parts.iter().enumerate().map(|(index, p)| json!({ "index": index, "name": p.name, "path": p.path, "depth": p.depth })).collect::<Vec<_>>(),
        "takes": file.takes,
        "cameras": file.cameras,
        "lights": file.lights,
    })
}

fn pick(names: &[&str], which: &Which, what: &str) -> Result<usize, ScriptError> {
    match which {
        Which::Place(n) if *n < names.len() => Ok(*n),
        Which::Place(n) => Err(ScriptError::NotFound(format!(
            "The model has no {what} number {n}."
        ))),
        Which::Key(key) => {
            let found: Vec<usize> = (0..names.len())
                .filter(|&i| names[i] == key.as_str())
                .collect();
            match found.as_slice() {
                [one] => Ok(*one),
                [] => Err(ScriptError::NotFound(format!(
                    "The model has no {what} called {key}."
                ))),
                _ => Err(bad(format!(
                    "The model has {} {what}s called {key}. Name one by its number.",
                    found.len()
                ))),
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SetArgs {
    comp: String,
    layer: String,
    material: Option<Which>,
    part: Option<Which>,
    param: String,
    value: Option<Value>,
    keys: Option<Vec<KeyArgs>>,
    expression: Option<String>,
}

pub(super) fn model_set(host: &dyn Host, a: SetArgs) -> Result<Value, ScriptError> {
    let store = host.store();
    let doc = store.snapshot();
    let comp = find_comp(&doc, &a.comp)?;
    let layer = find_layer(comp, &a.layer)?;
    let LayerKind::Model { item, .. } = &layer.kind else {
        return Err(bad(format!("{} is not a Model layer.", layer.name)));
    };
    let file = host.model_file(*item)?;
    let mut rows = host.model_rows(&doc, layer)?;
    let list: &mut Vec<EffectInstance> = match (&a.material, &a.part) {
        (Some(_), None) => &mut rows.materials,
        (None, Some(_)) => &mut rows.parts,
        _ => return Err(bad("Name a material or a part, one of them.")),
    };
    let index = match (&a.material, &a.part) {
        (Some(which), _) => {
            let names: Vec<&str> = file.materials.iter().map(String::as_str).collect();
            pick(&names, which, "material")?
        }
        (_, Some(Which::Key(key))) if file.parts.iter().any(|p| &p.path == key) => file
            .parts
            .iter()
            .position(|p| &p.path == key)
            .unwrap_or_default(),
        (_, Some(which)) => {
            let names: Vec<&str> = file.parts.iter().map(|p| p.name.as_str()).collect();
            pick(&names, which, "part")?
        }
        _ => return Err(bad("Name a material or a part, one of them.")),
    };
    let wanted = file.parts.get(index).map(|p| p.path.as_str());
    let at = match a.part {
        Some(_) => list
            .iter()
            .position(|r| r.custom_name.as_deref() == wanted)
            .ok_or_else(|| ScriptError::Failed("The part's rows went away.".into()))?,
        None => index,
    };
    let e = list
        .get_mut(at)
        .ok_or_else(|| ScriptError::Failed("The model's rows went away.".into()))?;
    let change = match (a.value, a.keys, a.expression) {
        (Some(value), None, None) => Change::Value(value),
        (None, Some(keys), None) => Change::Keys(super::keys::defaulted(keys, host.new_key_side())),
        (None, None, Some(text)) => Change::Expression(text),
        _ => return Err(bad("Give a value, keys or an expression, one of them.")),
    };
    set_param(comp, layer.start_offset.0, e, &a.param, change)?;
    let shown = e.clone();
    let kind = host.model_kind(&doc, layer, rows)?;
    commit(
        store,
        vec![Op::SetLayerKind {
            comp: comp.id,
            layer: layer.id,
            kind: Box::new(kind),
        }],
    )?;
    Ok(effect_json(index, &shown, layer.start_offset.0))
}
