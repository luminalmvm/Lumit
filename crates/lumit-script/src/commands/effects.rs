//! The effects on a layer: listing them, adding one by Lumit's name or After
//! Effects', and setting what they do.
//!
//! An After Effects effect, and a control named the way After Effects names
//! it, go through the importer's own table and conversions, so a script's
//! Gaussian Blur lands as the same effect does in an imported project.

use lumit_core::anim::{Animation, Property};
use lumit_core::fx::colour_stops::ColourRamp;
use lumit_core::fx::{self, schema::FxCategory, schema::ParamKind, schema::ParamSchema};
use lumit_core::group::LayerGroup;
use lumit_core::model::{
    Composition, Document, EffectInstance, EffectNamespace, EffectParam, EffectValue, Layer,
};
use lumit_core::ops::Op;
use lumit_core::store::DocumentStore;
use lumit_core::time::Rational;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use super::groups::find_group;
use super::keys::{
    animation_json, defaulted, expressed, keyed, underneath, Ease, Interp, KeyArgs, Named, Side,
    Values,
};
use super::{bad, commit, find_comp, find_layer, present, Time};
use crate::reach::{self, Reach};
use crate::{Host, ScriptError};

fn name_of(e: &EffectInstance) -> &str {
    e.custom_name
        .as_deref()
        .or_else(|| fx::builtins::schema(&e.effect.match_name).map(|s| s.label))
        .unwrap_or(&e.effect.match_name)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CatalogueArgs {
    query: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PressArgs {
    comp: String,
    layer: String,
    effect: Which,
    param: String,
    time: Option<Time>,
}

pub(super) fn press(host: &dyn Host, a: PressArgs) -> Result<Value, ScriptError> {
    let doc = host.store().snapshot();
    let comp = find_comp(&doc, &a.comp)?;
    let layer = find_layer(comp, &a.layer)?;
    let effect = &layer.effects[find_effect(layer, &a.effect)?];
    if !rows_of(effect)
        .iter()
        .any(|p| p.id == a.param && matches!(p.kind, ParamKind::Action))
    {
        return Err(bad(format!("{} is not an action on this effect.", a.param)));
    }
    let rate = comp.frame_rate;
    let time = a.time.unwrap_or(Time::Frame(0)).at(rate)?;
    let frame = u64::try_from(rate.frame_at(lumit_core::time::CompTime(time)))
        .map_err(|_| bad("Give a frame in the comp."))?;
    host.press(crate::Action {
        comp: comp.id,
        layer: layer.id,
        effect: effect.id,
        param: a.param,
        frame,
    })?;
    Ok(json!({"done": true, "effect": effect.id}))
}

pub(super) fn catalogue(a: CatalogueArgs) -> Value {
    let query = a.query.unwrap_or_default().to_lowercase();
    let effects: Vec<_> = fx::reference::reference().effects.into_iter()
        .filter(|e| e.label.to_lowercase().contains(&query) || e.match_name.to_lowercase().contains(&query))
        .map(|e| {
            let presets: Vec<_> = fx::builtins::def(e.match_name).into_iter()
                .flat_map(|d| d.presets()).map(|p| p.name).collect();
            json!({ "id": e.match_name, "name": e.label, "category": e.category, "params": e.params, "presets": presets })
        }).collect();
    json!({ "effects": effects })
}

/// Every control of `e`: its effect's own, then the ones its source declares,
/// such as an LFX effect's shader rows.
fn rows_of(e: &EffectInstance) -> Vec<&'static ParamSchema> {
    fx::builtins::def(&e.effect.match_name).map_or_else(Vec::new, |def| {
        def.schema().params.iter().chain(def.derived(e)).collect()
    })
}

fn label_of<'a>(e: &EffectInstance, id: &'a str) -> &'a str {
    rows_of(e)
        .into_iter()
        .find(|p| p.id == id)
        .map_or(id, |p| p.label)
}

fn options_of(e: &EffectInstance, id: &str) -> &'static [&'static str] {
    match rows_of(e).into_iter().find(|p| p.id == id).map(|p| &p.kind) {
        Some(ParamKind::Choice { options, .. }) => options,
        _ => &[],
    }
}

/// Store `row` on `e` at its default, as the panel does when a declared row
/// is first written. A button has nothing to store.
fn fill(e: &mut EffectInstance, row: &ParamSchema) {
    if let Some(value) = fx::builtins::default_param_value(&row.kind) {
        e.params.push(EffectParam::new(row.id, value));
    }
}

pub(super) fn row_of(e: &EffectInstance, key: &str) -> Option<EffectParam> {
    let mut e = e.clone();
    let rows = rows_of(&e);
    let key = fx::names::label_now(rows.iter().map(|p| p.label), key);
    for row in rows {
        if !e.params.iter().any(|p| p.id == row.id) {
            fill(&mut e, row);
        }
    }
    let at = (e.params.iter().position(|p| p.id == key)).or_else(|| {
        (e.params.iter()).position(|p| label_of(&e, &p.id).eq_ignore_ascii_case(key))
    })?;
    Some(e.params.swap_remove(at))
}

/// One effect as `effect.list` answers it. Key times are on the comp's
/// clock, `offset` ahead of the layer's.
pub(super) fn effect_json(index: usize, e: &EffectInstance, offset: Rational) -> Value {
    let mut e = e.clone();
    for row in rows_of(&e) {
        if !e.params.iter().any(|p| p.id == row.id) {
            fill(&mut e, row);
        }
    }
    let e = &e;
    let params: Vec<Value> = e
        .params
        .iter()
        .map(|p| {
            let (kind, value) = match &p.value {
                EffectValue::Float(v) => ("float", animation_json(v, offset)),
                EffectValue::Point(x, y) => (
                    "point",
                    json!([animation_json(x, offset), animation_json(y, offset)]),
                ),
                EffectValue::Colour(c) => (
                    "colour",
                    c.iter().map(|v| animation_json(v, offset)).collect(),
                ),
                EffectValue::Bool(on) => ("bool", json!(on)),
                EffectValue::Choice(n) => ("choice", json!(n)),
                EffectValue::Seed(n) => (
                    "seed",
                    p.keyed_seed()
                        .map_or(json!(n), |keys| animation_json(keys, offset)),
                ),
                EffectValue::Shape(points) => ("shape", json!(points)),
                EffectValue::Text(text) => ("text", json!(text)),
                EffectValue::File(file) => ("file", json!(file.path_at(0.0))),
                EffectValue::Layer(id) => ("layer", json!(id)),
                EffectValue::Clip(id) => ("clip", json!(id)),
                EffectValue::MaskPath(id) => ("mask", json!(id)),
                EffectValue::Gradient(ramp) => ("gradient", json!(ramp.stops)),
                EffectValue::Curve(points) => ("curve", json!(points)),
            };
            let mut row =
                json!({ "id": p.id, "label": label_of(e, &p.id), "kind": kind, "value": value });
            if let (EffectValue::Choice(_), options @ [_, ..]) = (&p.value, options_of(e, &p.id)) {
                row["options"] = json!(options);
            }
            if let EffectValue::Gradient(ramp) = &p.value {
                row["ends"] = json!([ramp.start, ramp.end]);
                row["midpoints"] = json!(ramp.midpoints);
            }
            row
        })
        .collect();
    json!({
        "id": e.id,
        "index": index,
        "effect": e.effect.match_name,
        "name": name_of(e),
        "enabled": e.enabled,
        "after_effects": lumit_import::map::table::ae_match_name_of(&e.effect.match_name),
        "params": params,
    })
}

#[derive(Clone, Copy)]
enum Owner<'a> {
    Layer(&'a Layer),
    Group(&'a LayerGroup),
}

#[derive(Clone, Copy)]
struct Target<'a> {
    comp: &'a Composition,
    owner: Owner<'a>,
}

impl<'a> Target<'a> {
    fn find(
        doc: &'a Document,
        comp: &str,
        layer: Option<&str>,
        group: Option<&str>,
    ) -> Result<Self, ScriptError> {
        let comp = find_comp(doc, comp)?;
        let owner = match (layer, group) {
            (Some(key), None) => Owner::Layer(find_layer(comp, key)?),
            (None, Some(key)) => Owner::Group(find_group(comp, key)?),
            _ => return Err(bad("Name a layer or a group, one of them.")),
        };
        Ok(Self { comp, owner })
    }

    fn again<'b>(self, doc: &'b Document) -> Result<Target<'b>, ScriptError> {
        let (comp, layer, group) = match self.owner {
            Owner::Layer(l) => (self.comp.id, Some(l.id.to_string()), None),
            Owner::Group(g) => (self.comp.id, None, Some(g.id.to_string())),
        };
        Target::find(doc, &comp.to_string(), layer.as_deref(), group.as_deref())
            .map_err(|_| ScriptError::Failed("It went away.".into()))
    }

    fn effects(self) -> &'a [EffectInstance] {
        match self.owner {
            Owner::Layer(l) => &l.effects,
            Owner::Group(g) => &g.effects,
        }
    }

    fn offset(self) -> Rational {
        match self.owner {
            Owner::Layer(l) => l.start_offset.0,
            Owner::Group(_) => Rational::ZERO,
        }
    }

    fn name(self) -> &'a str {
        match self.owner {
            Owner::Layer(l) => &l.name,
            Owner::Group(g) => &g.name,
        }
    }

    fn set(self, effects: Vec<EffectInstance>) -> Op {
        match self.owner {
            Owner::Layer(l) => {
                fx::effects::particulate::rows::set_effects(self.comp.id, l, effects)
            }
            Owner::Group(g) => Op::SetGroupEffects {
                comp: self.comp.id,
                group: g.id,
                effects,
            },
        }
    }

    fn json(self, index: usize) -> Value {
        effect_json(index, &self.effects()[index], self.offset())
    }

    fn stack_json(self) -> Vec<Value> {
        (0..self.effects().len()).map(|n| self.json(n)).collect()
    }
}

fn now(store: &DocumentStore, target: Target<'_>, id: Uuid) -> Result<Value, ScriptError> {
    let doc = store.snapshot();
    let target = target.again(&doc)?;
    let index = target
        .effects()
        .iter()
        .position(|e| e.id == id)
        .ok_or_else(|| ScriptError::Failed("The effect went away.".into()))?;
    Ok(target.json(index))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct GetArgs {
    comp: String,
    layer: Option<String>,
    group: Option<String>,
    effect: Which,
}

pub(super) fn get(host: &dyn Host, a: GetArgs) -> Result<Value, ScriptError> {
    let doc = host.store().snapshot();
    let target = Target::find(&doc, &a.comp, a.layer.as_deref(), a.group.as_deref())?;
    Ok(target.json(find_in(target.effects(), target.name(), &a.effect)?))
}

pub(super) fn remove(host: &dyn Host, a: GetArgs) -> Result<Value, ScriptError> {
    let store = host.store();
    let doc = store.snapshot();
    let target = Target::find(&doc, &a.comp, a.layer.as_deref(), a.group.as_deref())?;
    let mut effects = target.effects().to_vec();
    effects.remove(find_in(target.effects(), target.name(), &a.effect)?);
    fx::settle::settle(target.effects(), &mut effects);
    commit(store, vec![target.set(effects)])?;
    let doc = store.snapshot();
    Ok(json!({ "effects": target.again(&doc)?.stack_json() }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ListArgs {
    comp: String,
    layer: Option<String>,
    group: Option<String>,
}

pub(super) fn list(host: &dyn Host, a: ListArgs) -> Result<Value, ScriptError> {
    let doc = host.store().snapshot();
    let target = Target::find(&doc, &a.comp, a.layer.as_deref(), a.group.as_deref())?;
    Ok(json!({ "effects": target.stack_json() }))
}

/// The Lumit effect After Effects' effect `ae` imports as, with `controls`
/// set, each in the form an After Effects project is read in. `None` when
/// Lumit has nothing for it.
fn converted(ae: &str, controls: Vec<Value>, size: (f64, f64)) -> Option<EffectInstance> {
    let node: lumit_import::capture::Property =
        serde_json::from_value(json!({ "match_name": ae, "enabled": true, "group": controls }))
            .ok()?;
    let (mut made, _) = lumit_import::map::map_preset("Script", std::slice::from_ref(&node), size);
    made.pop()
        .filter(|e| e.effect.namespace != EffectNamespace::Placeholder)
}

/// A fresh effect called `name` in `comp`'s frame: Lumit's own by its id,
/// After Effects' by its match name or name, or Lumit's by its name. With it
/// comes the After Effects match name it was asked for by, if it was.
fn made(
    (w, h): (f64, f64),
    name: &str,
    imported: bool,
) -> Result<(EffectInstance, Option<String>), ScriptError> {
    let native = fx::catalogue::BUILTIN_DEFS
        .iter()
        .find(|d| d.schema().label.eq_ignore_ascii_case(name))
        .map(|d| d.schema().match_name);
    let ae = lumit_import::map::table::ae_match_name(name)
        .filter(|_| fx::builtins::def(name).is_none() && (imported || native.is_none()));
    let found = if fx::builtins::def(name).is_some() {
        fx::builtins::instantiate_for_raster(name, w, h)
    } else if let Some(ae) = &ae {
        converted(ae, Vec::new(), (w, h))
    } else {
        native.and_then(|id| fx::builtins::instantiate_for_raster(id, w, h))
    };
    let made = found
        .ok_or_else(|| ScriptError::NotFound(format!("Lumit has no effect called {name}.")))?;
    let joins = fx::builtins::schema(&made.effect.match_name)
        .is_some_and(|s| s.category == FxCategory::Compositing || s.category.is_driver());
    if joins || made.effect.match_name == lumit_core::comp_graph::NODE_GRAPH {
        return Err(bad(format!("{name} goes in a node graph, not on a layer.")));
    }
    Ok((made, ae))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AddArgs {
    comp: String,
    layer: Option<String>,
    group: Option<String>,
    effect: String,
    #[serde(default)]
    imported: bool,
    name: Option<String>,
}

pub(super) fn add(host: &dyn Host, a: AddArgs) -> Result<Value, ScriptError> {
    let store = host.store();
    let doc = store.snapshot();
    let target = Target::find(&doc, &a.comp, a.layer.as_deref(), a.group.as_deref())?;
    let comp = target.comp;
    let size = match target.owner {
        Owner::Layer(layer) => lumit_text::seed::seed_size(&doc, comp, layer),
        Owner::Group(_) => (comp.width, comp.height),
    };
    let (mut instance, ae) = made(
        (f64::from(size.0), f64::from(size.1)),
        &a.effect,
        a.imported,
    )?;
    if let Owner::Layer(layer) = target.owner {
        fx::builtins::point_self_layer_params_at(&mut instance, layer.id);
        fx::builtins::spread_on_art(&mut instance, &layer.kind);
        lumit_core::scene_layer::start_on(&layer.kind, &mut instance);
    }
    if let Owner::Group(group) = target.owner {
        if group.pass_through
            && !lumit_core::group::supports_pass_through(&instance.effect.match_name)
        {
            return Err(bad(
                "This effect needs a group with pass_through off. group.set turns it off.",
            ));
        }
    }
    instance.custom_name = a.name;
    let id = instance.id;
    let mut effects = target.effects().to_vec();
    effects.push(instance);
    fx::settle::settle(target.effects(), &mut effects);
    let mut ops = vec![target.set(effects.clone())];
    // A points effect landing below a producer is wired to it in the same
    // undo step, as Lumit's own Add effect does, so the stack works.
    if let Owner::Layer(layer) = target.owner {
        let mut graph = layer.graph.clone();
        if graph.wire_points_from_above(&effects, id) {
            ops.push(Op::SetLayerGraph {
                comp: comp.id,
                layer: layer.id,
                graph: Box::new(graph),
            });
        }
    }
    commit(store, ops)?;
    let mut answer = now(store, target, id)?;
    if let Some(ae) = ae {
        answer["after_effects"] = json!(ae);
    }
    Ok(answer)
}

/// An effect by its place in the stack, from 0 at the top, or by its id or
/// name.
#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum Which {
    Place(usize),
    Key(String),
}

pub(super) fn find_effect(layer: &Layer, which: &Which) -> Result<usize, ScriptError> {
    find_in(&layer.effects, &layer.name, which)
}

fn find_in(effects: &[EffectInstance], owner: &str, which: &Which) -> Result<usize, ScriptError> {
    let found = match which {
        Which::Place(n) => (*n < effects.len()).then_some(*n),
        Which::Key(key) => {
            let id = Uuid::try_parse(key).ok();
            effects
                .iter()
                .position(|e| Some(e.id) == id)
                .or_else(|| effects.iter().position(|e| name_of(e) == key))
                .or_else(|| {
                    effects
                        .iter()
                        .position(|e| name_of(e).eq_ignore_ascii_case(key))
                })
        }
    };
    found.ok_or_else(|| {
        let which = match which {
            Which::Place(n) => format!("number {n}"),
            Which::Key(key) => format!("called {key}"),
        };
        ScriptError::NotFound(format!("{owner} has no effect {which}."))
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SetArgs {
    comp: String,
    layer: Option<String>,
    group: Option<String>,
    effect: Which,
    enabled: Option<bool>,
    index: Option<usize>,
    preset: Option<String>,
    time: Option<Time>,
    #[serde(default, deserialize_with = "present")]
    name: Option<Option<String>>,
    param: Option<String>,
    #[serde(default, deserialize_with = "present")]
    value: Option<Value>,
    keys: Option<Vec<KeyArgs>>,
    expression: Option<String>,
    mixing: Option<String>,
}

pub(super) enum Change {
    Value(Value),
    Keys(Vec<KeyArgs>),
    Expression(String),
}

pub(super) fn set(
    host: &dyn Host,
    reach: Option<&Reach>,
    a: SetArgs,
) -> Result<Value, ScriptError> {
    let store = host.store();
    let doc = store.snapshot();
    let target = Target::find(&doc, &a.comp, a.layer.as_deref(), a.group.as_deref())?;
    let index = find_in(target.effects(), target.name(), &a.effect)?;
    let mut effects = target.effects().to_vec();
    let e = effects
        .get_mut(index)
        .ok_or_else(|| ScriptError::Failed("The effect went away.".into()))?;
    if let Some(on) = a.enabled {
        e.enabled = on;
    }
    if let Some(name) = a.name {
        e.custom_name = name;
    }
    let frame = || {
        let (w, h) = match target.owner {
            Owner::Layer(l) => lumit_text::seed::seed_size(&doc, target.comp, l),
            Owner::Group(_) => (target.comp.width, target.comp.height),
        };
        (f64::from(w), f64::from(h))
    };
    if let Some(name) = a.preset {
        let preset = fx::presets::presets(e)
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(&name))
            .ok_or_else(|| bad(format!("This effect has no preset called {name}.")))?;
        let at = a
            .time
            .unwrap_or(Time::Frame(0))
            .at(target.comp.frame_rate)?
            .checked_sub(target.offset())
            .map_err(|_| bad("That time is out of range."))?;
        fx::presets::apply(e, preset, at, frame());
    } else if a.time.is_some() {
        return Err(bad("Give a preset with time."));
    }
    let change = match (a.value, a.keys, a.expression) {
        (Some(value), None, None) => Some(Change::Value(value)),
        (None, Some(keys), None) => Some(Change::Keys(defaulted(keys, host.new_key_side()))),
        (None, None, Some(text)) => Some(Change::Expression(text)),
        (None, None, None) => None,
        _ => return Err(bad("Give a value, keys or an expression, one at a time.")),
    };
    match (a.param, change) {
        (Some(key), Some(mut change)) => {
            if let Change::Value(Value::String(text)) = &mut change {
                match row_of(e, &key).map(|p| p.value) {
                    Some(EffectValue::File(_)) => {
                        let path = reach::plain(std::path::Path::new(text))?;
                        if let Some(reach) = reach {
                            *text = reach.footage(host, path)?.to_string_lossy().into_owned();
                        }
                    }
                    Some(EffectValue::MaskPath(_)) => {
                        let Owner::Layer(layer) = target.owner else {
                            return Err(bad("A layer group has no masks."));
                        };
                        let mask = layer
                            .masks
                            .iter()
                            .find(|m| m.id.to_string() == *text || m.name == *text)
                            .ok_or_else(|| bad(format!("There is no mask called {text}.")))?;
                        *text = mask.id.to_string();
                    }
                    _ => {}
                }
            }
            set_param(target.comp, target.offset(), e, &key, change)?;
            if let Some(mixing) = &a.mixing {
                set_mixing(e, &key, mixing)?;
            }
        }
        (Some(key), None) => match &a.mixing {
            Some(mixing) => set_mixing(e, &key, mixing)?,
            None => return Err(bad("Give the control a value, keys or an expression.")),
        },
        (None, None) if a.mixing.is_none() => {}
        (None, _) => return Err(bad("Name the control with param.")),
    }
    let id = e.id;
    if let Some(to) = a.index {
        if to >= effects.len() {
            return Err(bad("That position is outside the effect stack."));
        }
        let moved = effects.remove(index);
        effects.insert(to, moved);
    }
    fx::settle::settle(target.effects(), &mut effects);
    fx::settle::fit(target.effects(), &mut effects, &frame);
    commit(store, vec![target.set(effects)])?;
    now(store, target, id)
}

fn set_mixing(e: &mut EffectInstance, key: &str, mixing: &str) -> Result<(), ScriptError> {
    let name = mixing.to_ascii_lowercase();
    let known = lumit_core::oklab::MIXING_NAMES.contains(&name.as_str());
    if !known && name != "project" {
        return Err(bad(
            "Colour mixing is Project, OKLab, OKLCh, RGB or Display.",
        ));
    }
    let n = (e.params.iter().position(|p| p.id == key))
        .or_else(|| (e.params.iter()).position(|p| label_of(e, &p.id).eq_ignore_ascii_case(key)))
        .ok_or_else(|| bad("Set the colour before its mixing."))?;
    let EffectValue::Colour(channels) = &mut e.params[n].value else {
        return Err(bad("Only a colour control mixes its keys."));
    };
    lumit_core::oklab::set_keyed_mixing(channels, known.then_some(name.as_str()));
    Ok(())
}

pub(super) fn set_param(
    comp: &Composition,
    offset: Rational,
    e: &mut EffectInstance,
    key: &str,
    change: Change,
) -> Result<(), ScriptError> {
    let rows = rows_of(e);
    let key = fx::names::label_now(rows.iter().map(|p| p.label), key);
    let physical = fx::effects::particulate::convert::is_physical(e);
    let classic = |id: &str| physical && fx::effects::particulate::convert::rule(id).is_some();
    let declared = rows
        .iter()
        .find(|p| p.id == key)
        .or_else(|| (rows.iter()).find(|p| !classic(p.id) && p.label.eq_ignore_ascii_case(key)));
    if let Some(row) = declared.filter(|row| !e.params.iter().any(|p| p.id == row.id)) {
        fill(e, row);
    }
    let own = e.params.iter().position(|p| p.id == key).or_else(|| {
        (e.params.iter())
            .position(|p| !classic(&p.id) && label_of(e, &p.id).eq_ignore_ascii_case(key))
    });
    match own {
        Some(n) => {
            let was = e.params[n].clone();
            let what = label_of(e, &was.id).to_owned();
            let options = options_of(e, &was.id);
            set_own(comp, offset, &mut e.params[n].value, &what, options, change)?;
            e.params[n].seed_keys = None;
            let height = f64::from(comp.height);
            match fx::effects::particulate::convert::alias(e, &was.id, &was, height) {
                Some(Err(_)) => Err(bad(format!("{what} has no counterpart on Physical."))),
                _ => Ok(()),
            }
        }
        None => set_after_effects(comp, offset, e, key, change),
    }
}

/// Set one of Lumit's controls, in Lumit's own units.
fn set_own(
    comp: &Composition,
    offset: Rational,
    value: &mut EffectValue,
    what: &str,
    options: &[&str],
    change: Change,
) -> Result<(), ScriptError> {
    let channels: Vec<&mut Property> = match value {
        EffectValue::Float(p) => vec![p],
        EffectValue::Point(x, y) => vec![x, y],
        EffectValue::Colour(c) => c.iter_mut().collect(),
        EffectValue::Bool(on) => {
            *on = match change {
                Change::Value(Value::Bool(b)) => b,
                Change::Value(Value::Number(n)) => n.as_f64() != Some(0.0),
                _ => return Err(bad(format!("{what} is a switch, set with true or false."))),
            };
            return Ok(());
        }
        EffectValue::Choice(n) | EffectValue::Seed(n) => {
            let picked = match change {
                Change::Value(Value::String(label)) => options
                    .iter()
                    .position(|o| *o == label)
                    .or_else(|| options.iter().position(|o| o.eq_ignore_ascii_case(&label))),
                Change::Value(v) => v
                    .as_u64()
                    .and_then(|n| usize::try_from(n).ok())
                    .filter(|n| options.is_empty() || *n < options.len()),
                _ => None,
            };
            *n = picked
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(|| match options {
                    [] => bad(format!("{what} takes a whole number.")),
                    _ => bad(format!(
                        "{what} takes one of {}, or its number from 0.",
                        options.join(", ")
                    )),
                })?;
            return Ok(());
        }
        // An outline: `[[x, y], ...]` in -1..1 of its box, read as the
        // render reads it.
        EffectValue::Shape(points) => {
            *points = match change {
                Change::Value(v) => serde_json::from_value::<Vec<[f32; 2]>>(v).ok(),
                _ => None,
            }
            .ok_or_else(|| bad(format!("{what} takes a list of [x, y] points.")))?;
            return Ok(());
        }
        // Another layer of the comp, by id or name, or null for none.
        EffectValue::Layer(picked) => {
            *picked = match change {
                Change::Value(Value::Null) => None,
                Change::Value(Value::String(key)) => Some(find_layer(comp, &key)?.id),
                _ => return Err(bad(format!("{what} takes a layer's id or name, or null."))),
            };
            return Ok(());
        }
        // A curve: `[[x, y], ...]` points in 0..1, as its editor keeps them.
        EffectValue::Curve(points) => {
            *points = match change {
                Change::Value(v) => serde_json::from_value::<Vec<[f32; 2]>>(v).ok(),
                _ => None,
            }
            .ok_or_else(|| bad(format!("{what} takes a list of [x, y] points.")))?;
            return Ok(());
        }
        EffectValue::Text(text) => {
            let Change::Value(Value::String(next)) = change else {
                return Err(bad(format!("{what} takes text.")));
            };
            *text = next;
            return Ok(());
        }
        EffectValue::Gradient(ramp) => {
            let Change::Value(v) = change else {
                return Err(bad(format!("{what} takes gradient stops.")));
            };
            let whole = v.is_object();
            let next: ColourRamp = serde_json::from_value(v)
                .map_err(|_| bad(format!("{what} takes a list of gradient stops.")))?;
            if whole {
                *ramp = next;
            } else {
                ramp.stops = next.stops;
            }
            return Ok(());
        }
        EffectValue::File(file) => {
            *file = match change {
                Change::Value(Value::Null) => lumit_core::model::FileParam::empty(),
                Change::Value(Value::String(path)) => lumit_core::model::FileParam::single(path),
                _ => return Err(bad(format!("{what} takes a file path or null."))),
            };
            return Ok(());
        }
        EffectValue::MaskPath(id) => {
            *id = match change {
                Change::Value(Value::Null) => None,
                Change::Value(Value::String(key)) => {
                    Some(Uuid::try_parse(&key).map_err(|_| bad("Give a mask id."))?)
                }
                _ => return Err(bad(format!("{what} takes a mask or null."))),
            };
            return Ok(());
        }
        EffectValue::Clip(_) => return Err(bad(format!("{what} cannot be set from a script."))),
    };
    // A colour may leave its alpha alone.
    let len = channels.len();
    let axes = |values: &Values| -> Result<usize, ScriptError> {
        let n = match values {
            Values::One(_) => 1,
            Values::Many(v) => v.len(),
        };
        if n == len || (len == 4 && n == 3) {
            Ok(n)
        } else if len == 1 {
            Err(bad(format!("{what} takes one number.")))
        } else {
            Err(bad(format!("{what} takes {len} values.")))
        }
    };
    match change {
        Change::Value(v) => {
            let values: Values =
                serde_json::from_value(v).map_err(|_| bad(format!("{what} takes numbers.")))?;
            axes(&values)?;
            for (p, v) in channels.into_iter().zip(values.list()) {
                p.set_animation(Animation::Static(v));
            }
        }
        Change::Keys(keys) => {
            let animations = keyed(keys, comp.frame_rate, offset, axes)?;
            for (p, animation) in channels.into_iter().zip(animations) {
                p.set_animation(animation);
            }
        }
        Change::Expression(text) => {
            let values: Vec<f64> = channels.iter().map(|p| underneath(p)).collect();
            let mut seed = None;
            for (axis, p) in channels.into_iter().enumerate() {
                *p = expressed(p, &text, &values, axis, &mut seed);
            }
        }
    }
    Ok(())
}

/// A side of a key as an After Effects project gives it: its interpolation,
/// and its ease when it has one.
fn ae_side(interp: Interp, side: Option<&Side>) -> (&'static str, Value) {
    let ease = |e: &Ease| json!({ "speed": e.speed, "influence": e.influence });
    match side {
        None => match interp {
            Interp::Hold => ("HOLD", Value::Null),
            Interp::Linear => ("LINEAR", Value::Null),
        },
        Some(Side::Named(Named::Hold)) => ("HOLD", Value::Null),
        Some(Side::Named(Named::Linear) | Side::Dynamic(_)) => ("LINEAR", Value::Null),
        Some(Side::Named(_)) => ("BEZIER", Value::Null),
        Some(Side::Ease(e)) => ("BEZIER", json!([ease(e)])),
        Some(Side::Eases(list)) => ("BEZIER", list.iter().map(ease).collect()),
    }
}

fn nudged(value: &Value) -> Value {
    match value {
        Value::Number(n) => json!(n.as_f64().unwrap_or(0.0) + 1.0),
        Value::Bool(on) => json!(!on),
        Value::Array(items) => items.iter().map(nudged).collect(),
        other => other.clone(),
    }
}

fn differing(a: &EffectInstance, b: &EffectInstance) -> Vec<String> {
    a.params
        .iter()
        .filter(|p| {
            b.params
                .iter()
                .find(|q| q.id == p.id)
                .is_none_or(|q| q.value != p.value)
        })
        .map(|p| p.id.clone())
        .collect()
}

/// Set an After Effects control by its match name, such as
/// `ADBE Gaussian Blur 2-0001`, through the importer's conversion of it. The
/// controls it drives are found by converting the effect with and without
/// it.
fn set_after_effects(
    comp: &Composition,
    offset: Rational,
    e: &mut EffectInstance,
    key: &str,
    change: Change,
) -> Result<(), ScriptError> {
    let missing = || ScriptError::NotFound(format!("{} has no control called {key}.", name_of(e)));
    // After Effects names an effect's controls after the effect, numbered.
    let ae = key
        .rsplit_once('-')
        .filter(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .map(|(ae, _)| ae)
        .ok_or_else(missing)?;
    let size = (f64::from(comp.width), f64::from(comp.height));
    let bare = converted(ae, Vec::new(), size)
        .filter(|bare| bare.effect.match_name == e.effect.match_name)
        .ok_or_else(missing)?;

    let rate = comp.frame_rate;
    // The keys' own times and sides, which importing rounds or eases, to put
    // back afterwards.
    let mut times = Vec::new();
    let mut sides = Vec::new();
    let mut control = json!({ "match_name": key });
    match change {
        Change::Value(v) => control["value"] = v,
        Change::Keys(keys) => {
            let mut list = Vec::new();
            for k in keys {
                let time = k
                    .time
                    .at(rate)?
                    .checked_sub(offset)
                    .map_err(|_| bad("That time is out of range."))?;
                if times.last().is_some_and(|last| time <= *last) {
                    return Err(bad("Each key needs a time after the one before it."));
                }
                let (in_interp, in_ease) = ae_side(k.interp.unwrap_or_default(), k.into.as_ref());
                let (out_interp, out_ease) = ae_side(k.interp.unwrap_or_default(), k.out.as_ref());
                list.push(json!({
                    "t": time.to_f64(),
                    "v": match &k.value {
                        Values::One(v) => json!(v),
                        Values::Many(v) => json!(v),
                    },
                    "in_interp": in_interp,
                    "out_interp": out_interp,
                    "in_ease": in_ease,
                    "out_ease": out_ease,
                }));
                times.push(time);
                sides.push((k.into, k.out));
            }
            control["keyframes"] = Value::Array(list);
        }
        Change::Expression(text) => {
            control["expression"] = json!(text);
            control["expression_enabled"] = json!(true);
        }
    }
    let set = converted(ae, vec![control.clone()], size).ok_or_else(missing)?;
    let mut driven = differing(&set, &bare);
    if driven.is_empty() {
        // Set to where After Effects starts it, so nothing moved. A step
        // away shows which controls it drives.
        if let Some(v) = control.get_mut("value") {
            *v = nudged(v);
        }
        if let Some(Value::Array(keys)) = control.get_mut("keyframes") {
            for k in keys {
                k["v"] = nudged(&k["v"]);
            }
        }
        let away = converted(ae, vec![control], size).ok_or_else(missing)?;
        driven = differing(&away, &bare);
    }
    if driven.is_empty() {
        return Err(missing());
    }
    for id in driven {
        let (Some(from), Some(to)) = (
            set.params.iter().find(|p| p.id == id),
            e.params.iter_mut().find(|p| p.id == id),
        ) else {
            continue;
        };
        to.value = from.value.clone();
        to.seed_keys = None;
        let channels: Vec<&mut Property> = match &mut to.value {
            EffectValue::Float(p) => vec![p],
            EffectValue::Point(x, y) => vec![x, y],
            EffectValue::Colour(c) => c.iter_mut().collect(),
            _ => Vec::new(),
        };
        for (axis, p) in channels.into_iter().enumerate() {
            let Animation::Keyframed(keys) = &mut p.animation else {
                continue;
            };
            if keys.len() != times.len() {
                continue;
            }
            for (key, (time, (into, out))) in keys.iter_mut().zip(times.iter().zip(&sides)) {
                key.time = *time;
                // Importing reads an automatic side as an ease, which a
                // script asked for by name.
                if let Some(side @ Side::Named(Named::Auto | Named::Clamped)) = into {
                    key.interp_in = side.on(axis);
                }
                if let Some(side @ Side::Named(Named::Auto | Named::Clamped)) = out {
                    key.interp_out = side.on(axis);
                }
            }
        }
    }
    Ok(())
}
