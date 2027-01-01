use lumit_core::ops::Op;
use lumit_core::reactions::{self, Ask, Hearing, Reaction};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use uuid::Uuid;

use super::effects::{find_effect, set_param, Change, Which};
use super::{bad, commit, find_comp, find_layer};
use crate::{Host, ScriptError};

#[derive(Deserialize)]
#[serde(untagged)]
enum Rows {
    One(String),
    Many(Vec<String>),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ReactArgs {
    comp: String,
    layer: String,
    effect: Option<Which>,
    param: Rows,
    reaction: String,
    listen: Option<String>,
    band: Option<Uuid>,
    amount: Option<f64>,
    #[serde(default)]
    settings: Map<String, Value>,
}

pub(super) fn react(host: &dyn Host, a: ReactArgs) -> Result<Value, ScriptError> {
    let store = host.store();
    let doc = store.snapshot();
    let comp = find_comp(&doc, &a.comp)?;
    let layer = find_layer(comp, &a.layer)?;
    let reaction = Reaction::from_id(&a.reaction)
        .ok_or_else(|| bad(format!("There is no reaction called {}.", a.reaction)))?;
    if a.band.is_some() && !a.settings.is_empty() {
        return Err(bad("A shared band keeps its own settings."));
    }
    let hearing = match (a.band, &a.listen) {
        (Some(id), _) => Hearing::Band(id),
        (None, Some(key)) => Hearing::Layer(find_layer(comp, key)?.id),
        (None, None) => Hearing::Comp,
    };
    let ask = Ask {
        reaction,
        hearing,
        amount: a.amount,
        at: 0.0,
    };
    let asked = match a.param {
        Rows::One(row) => vec![row],
        Rows::Many(rows) => rows,
    };
    let refused = |e: reactions::ReactionError| bad(e.to_string());
    let (effects, mut graph) = match &a.effect {
        None => {
            let rows: Vec<&str> = asked.iter().map(String::as_str).collect();
            let (effects, graph) =
                reactions::react_transform(comp, layer, &rows, ask).map_err(refused)?;
            (Some(effects), graph)
        }
        Some(which) => {
            let target = &layer.effects[find_effect(layer, which)?];
            let def = lumit_core::fx::builtins::def(&target.effect.match_name);
            let rows: Vec<&str> = asked
                .iter()
                .map(|name| {
                    def.into_iter()
                        .flat_map(|d| d.schema().params.iter().chain(d.derived(target)))
                        .find(|p| p.id == name || p.label.eq_ignore_ascii_case(name))
                        .map_or(name.as_str(), |p| p.id)
                })
                .collect();
            let graph =
                reactions::react(comp, &layer.graph, target, &rows, ask).map_err(refused)?;
            (None, graph)
        }
    };
    let before = layer.graph.nodes.len();
    if let Some(band) = graph.nodes.get_mut(before) {
        for (key, value) in &a.settings {
            let change = Change::Value(value.clone());
            set_param(comp, layer.start_offset.0, band, key, change)?;
        }
    }
    let made: Vec<String> = graph.nodes[before..]
        .iter()
        .map(|n| n.id.to_string())
        .collect();
    let (comp, layer) = (comp.id, layer.id);
    let mut ops = Vec::new();
    ops.extend(effects.map(|effects| Op::SetLayerEffects {
        comp,
        layer,
        effects,
    }));
    ops.push(Op::SetLayerGraph {
        comp,
        layer,
        graph: Box::new(graph),
    });
    commit(store, ops)?;
    Ok(json!({ "drivers": made }))
}
