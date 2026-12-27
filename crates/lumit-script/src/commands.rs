mod clips;
mod comps;
mod drive;
mod effects;
mod grade;
mod groups;
mod items;
mod keys;
mod layers;
mod models;
pub(crate) mod project;
pub(crate) mod read;
mod sample;
mod templates;
mod write;

use std::path::{Path, PathBuf};

use lumit_core::model::{Composition, Document, Layer, LayerKind, ProjectItem};
use lumit_core::ops::Op;
use lumit_core::store::DocumentStore;
use lumit_core::time::{CompTime, FrameRate, Rational};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::reach::{self, Reach};
use crate::{Command, Host, ScriptError};

// Pieces of schema the commands share. Macros rather than consts so
// `concat!` can splice them into each command's schema text.
macro_rules! none {
    () => {
        r#"{"type":"object","properties":{},"additionalProperties":false}"#
    };
}
macro_rules! comp {
    () => {
        r#"{"type":"string","description":"The comp's id or name"}"#
    };
}
macro_rules! layer {
    () => {
        r#"{"type":"string","description":"The layer's id, or its name in the comp"}"#
    };
}
macro_rules! time {
    () => {
        r#"{"oneOf":[{"type":"integer","description":"A frame on the comp's rate"},{"type":"object","properties":{"num":{"type":"integer"},"den":{"type":"integer","minimum":1}},"required":["num","den"],"additionalProperties":false,"description":"Exact seconds"}]}"#
    };
}
macro_rules! ease {
    () => {
        r#"{"type":"object","properties":{"speed":{"type":"number","description":"Units a second"},"influence":{"type":"number","minimum":0.1,"maximum":1000,"description":"Per cent of the span"}},"additionalProperties":false}"#
    };
}
macro_rules! side {
    () => {
        concat!(
            r#"{"description":"Linear, hold, auto or clamped, an ease, a list with an ease for each value, or a back, bounce or elastic","oneOf":[{"enum":["linear","hold","auto","clamped"]},"#,
            ease!(),
            r#",{"type":"object","properties":{"type":{"enum":["back","bounce","elastic"]},"direction":{"enum":["in","out","in_out"]},"amplitude":{"type":"number","description":"A multiple of the usual strength, 1 when left out"},"period":{"type":"number","description":"Elastic's period as a fraction of the span, or a tenth of the number of bounces for a bounce, 0.3 when left out"}},"required":["type","direction"],"additionalProperties":false}"#,
            r#",{"type":"array","minItems":1,"items":"#,
            ease!(),
            r#"}]}"#
        )
    };
}
macro_rules! side_in {
    () => {
        concat!(
            r#"{"description":"Linear, hold, auto or clamped, an ease, or a list with an ease for each value","oneOf":[{"enum":["linear","hold","auto","clamped"]},"#,
            ease!(),
            r#",{"type":"array","minItems":1,"items":"#,
            ease!(),
            r#"}]}"#
        )
    };
}
macro_rules! key {
    ($value:literal) => {
        concat!(
            r#"{"type":"object","properties":{"time":"#,
            time!(),
            r#","value":"#,
            $value,
            r#","interp":{"enum":["linear","hold"]},"in":"#,
            side_in!(),
            r#","out":"#,
            side!(),
            r#"},"required":["time","value"],"additionalProperties":false}"#
        )
    };
}
macro_rules! expression {
    () => {
        r#"{"type":"string","description":"A JavaScript expression, as After Effects writes them"}"#
    };
}
macro_rules! keys_form {
    ($names:literal, $value:literal) => {
        concat!(
            r#"{"properties":{"comp":"#,
            comp!(),
            r#","layer":"#,
            layer!(),
            r#","property":{"enum":"#,
            $names,
            r#"},"value":"#,
            $value,
            r#","keys":{"type":"array","minItems":1,"items":"#,
            key!($value),
            r#"},"expression":"#,
            expression!(),
            r#"},"additionalProperties":false,"oneOf":[{"required":["value"]},{"required":["keys"]},{"required":["expression"]}]}"#
        )
    };
}
macro_rules! owner {
    () => {
        concat!(
            r#""comp":"#,
            comp!(),
            r#","layer":"#,
            layer!(),
            r#","group":{"type":"string","description":"A layer group's id or name, in place of a layer"}"#
        )
    };
}
macro_rules! times {
    () => {
        concat!(
            r#""times":{"type":"array","minItems":1,"maxItems":100000,"items":"#,
            time!(),
            r#"}"#
        )
    };
}
macro_rules! rate {
    () => {
        r#"{"description":"1 to 999 frames a second","oneOf":[{"type":"integer","minimum":1,"maximum":999},{"type":"object","properties":{"num":{"type":"integer","minimum":1},"den":{"type":"integer","minimum":1}},"required":["num","den"],"additionalProperties":false}]}"#
    };
}
macro_rules! control_values {
    () => {
        r#"{"type":"object","description":"Control, by id or label, to its value: a number, a point as [x, y], a colour as #RRGGBB or [r, g, b, a] scene-linear, true or false, a menu option's name or number from 0, text, a font as {family, face}, or a footage item's or comp's id or name"}"#
    };
}
macro_rules! comp_settings {
    () => {
        concat!(
            r#""name":{"type":"string"},"width":{"type":"integer","minimum":16,"maximum":16384},"height":{"type":"integer","minimum":16,"maximum":16384},"frame_rate":"#,
            rate!(),
            r#","duration":{"description":"At most 3 hours","allOf":["#,
            time!(),
            r#"]},"background":{"type":"array","items":{"type":"number"},"minItems":4,"maxItems":4,"description":"Scene-linear RGBA"}"#
        )
    };
}

mod catalogue;

pub const COMMANDS: &[Command] = catalogue::ALL;

/// `reach`, when there is one, is where the command's paths may go.
pub(crate) fn run(
    host: &dyn Host,
    reach: Option<&Reach>,
    name: &str,
    args: Value,
) -> Result<Value, ScriptError> {
    match name {
        "project.info" => project_info(host, parse(args)?),
        "project.save" => project_save(host, reach, parse(args)?),
        "project.pack" => project::pack(host, reach, parse(args)?),
        "project.set" => project::project_set(host, reach, parse(args)?),
        "undo" => undo(host, parse(args)?, true),
        "redo" => undo(host, parse(args)?, false),
        "comp.list" => comps::comp_list(host, parse(args)?),
        "comp.get" => comps::comp_get(host, parse(args)?),
        "comp.new" => comps::comp_new(host, parse(args)?),
        "comp.set" => comps::comp_set(host, parse(args)?),
        "comp.precompose" => comps::comp_precompose(host, parse(args)?),
        "comp.open" => comps::comp_open(host, parse(args)?),
        "comp.active" => comps::comp_active(host, parse(args)?),
        "comp.frame" => comps::comp_frame(host, reach, parse(args)?),
        "item.list" => items::item_list(host, parse(args)?),
        "item.set" => items::item_set(host, parse(args)?),
        "folder.new" => items::folder_new(host, parse(args)?),
        "layer.add_many" => layers::layer_add_many(host, parse(args)?),
        "layer.add" => layers::layer_add(host, parse(args)?),
        "shape.add" => layers::shape_add(host, parse(args)?),
        "layer.read" => write::layer_read(host, parse(args)?),
        "layer.write" => write::layer_write(host, parse(args)?),
        "comp.write" => write::comp_write(host, parse(args)?),
        "group.new" => groups::group_new(host, parse(args)?),
        "group.set" => groups::group_set(host, parse(args)?),
        "group.delete" => groups::group_delete(host, parse(args)?),
        "layer.composite" => layers::layer_composite(host, parse(args)?),
        "layer.get" => layers::layer_get(host, parse(args)?),
        "layer.sample" => sample::layer_sample(host, parse(args)?),
        "layer.place" => sample::layer_place(host, parse(args)?),
        "camera.pose" => sample::camera_pose(host, parse(args)?),
        "layer.set" => layers::layer_set(host, parse(args)?),
        "layer.delete" => layers::layer_delete(host, parse(args)?),
        "clip.list" => clips::list(host, parse(args)?),
        "clip.add" => clips::edit(host, parse(args)?, true),
        "clip.set" => clips::edit(host, parse(args)?, false),
        "clip.delete" => clips::delete(host, parse(args)?),
        "layer.keys" => keys::layer_keys(host, parse(args)?),
        "markers.set" => keys::markers_set(host, parse(args)?),
        "effect.catalogue" => Ok(effects::catalogue(parse(args)?)),
        "effect.press" => effects::press(host, parse(args)?),
        "effect.list" => effects::list(host, parse(args)?),
        "effect.get" => effects::get(host, parse(args)?),
        "effect.add" => effects::add(host, parse(args)?),
        "effect.set" => effects::set(host, reach, parse(args)?),
        "effect.remove" => effects::remove(host, parse(args)?),
        "model.info" => models::model_info(host, parse(args)?),
        "model.set" => models::model_set(host, parse(args)?),
        "layer.drive" => drive::drive(host, parse(args)?),
        "grade.get" => grade::get(host, parse(args)?),
        "grade.set" => grade::set(host, parse(args)?),
        "grade.groups" => grade::group_list(host, parse(args)?),
        "footage.import" => items::footage_import(host, reach, parse(args)?),
        "blender.import" => items::blender_import(host, reach, parse(args)?),
        "lottie.import" => items::lottie_import(host, reach, parse(args)?),
        "svg.import" => items::svg_import(host, reach, parse(args)?),
        "export.start" => items::export_start(host, reach, parse(args)?),
        "export.save_preset" => items::save_preset(host, parse(args)?),
        "export.vector" => items::export_vector(host, reach, parse(args)?),
        "export.status" => items::export_status(host, parse(args)?),
        "export.cancel" => items::export_cancel(host, parse(args)?),
        "comp.controls" => templates::comp_controls(host, parse(args)?),
        "layer.values" => templates::layer_values(host, parse(args)?),
        "data.rows" => templates::data_rows(host, reach, parse(args)?),
        "data.export" => templates::data_export(host, reach, parse(args)?),
        "template.list" => templates::template_list(host, parse(args)?),
        "template.place" => templates::template_place(host, reach, parse(args)?),
        "template.save" => templates::template_save(host, parse(args)?),
        _ => Err(ScriptError::UnknownCommand(name.to_owned())),
    }
}

/// `args` as the command's own argument type. Null is no arguments.
fn parse<T: DeserializeOwned>(args: Value) -> Result<T, ScriptError> {
    let args = match args {
        Value::Null => json!({}),
        args => args,
    };
    serde_json::from_value(args).map_err(|e| ScriptError::BadArgs(e.to_string()))
}

/// For a field that can be left out or set to null, and the two mean
/// different things.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

fn bad(message: impl Into<String>) -> ScriptError {
    ScriptError::BadArgs(message.into())
}

/// Commit `ops` as one undo step: one op as itself, more as a batch.
fn commit(store: &DocumentStore, ops: Vec<Op>) -> Result<(), ScriptError> {
    let op = match <[Op; 1]>::try_from(ops) {
        Ok([op]) => op,
        Err(ops) if ops.is_empty() => return Ok(()),
        Err(ops) => Op::Batch { ops },
    };
    store.commit(op)?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoArgs {}

/// A time on the wire: a frame on the comp's rate, or exact seconds.
#[derive(Deserialize, Clone, Copy)]
#[serde(untagged)]
enum Time {
    Frame(i64),
    Exact { num: i64, den: i64 },
}

impl Time {
    fn at(self, rate: FrameRate) -> Result<Rational, ScriptError> {
        match self {
            Time::Frame(n) => rate.time_of_frame(n).map(|t| t.0),
            Time::Exact { num, den } => Rational::new(num, den),
        }
        .map_err(|_| bad("That time is out of range."))
    }
}

fn exact(t: Rational) -> Value {
    json!({ "num": t.num(), "den": t.den() })
}

fn find_comp<'a>(doc: &'a Document, key: &str) -> Result<&'a Composition, ScriptError> {
    Uuid::try_parse(key)
        .ok()
        .and_then(|id| doc.comp(id))
        .or_else(|| {
            doc.items.iter().find_map(|item| match item {
                ProjectItem::Composition(c) if c.name == key => Some(&**c),
                _ => None,
            })
        })
        .ok_or_else(|| ScriptError::NotFound(format!("There is no comp called \"{key}\".")))
}

fn find_layer<'a>(comp: &'a Composition, key: &str) -> Result<&'a Layer, ScriptError> {
    let id = Uuid::try_parse(key).ok();
    comp.layers
        .iter()
        .find(|l| Some(l.id) == id)
        .or_else(|| comp.layers.iter().find(|l| l.name == key))
        .ok_or_else(|| {
            ScriptError::NotFound(format!(
                "There is no layer called \"{key}\" in {}.",
                comp.name
            ))
        })
}

fn find_footage(doc: &Document, key: &str) -> Result<Uuid, ScriptError> {
    let id = Uuid::try_parse(key).ok();
    doc.items
        .iter()
        .find_map(|item| match item {
            ProjectItem::Footage(f) if Some(f.id) == id || f.name == key => Some(f.id),
            _ => None,
        })
        .ok_or_else(|| ScriptError::NotFound(format!("There is no footage called \"{key}\".")))
}

fn comp_json(c: &Composition) -> Value {
    json!({
        "id": c.id,
        "name": c.name,
        "width": c.width,
        "height": c.height,
        "frame_rate": { "num": c.frame_rate.num(), "den": c.frame_rate.den() },
        "duration": exact(c.duration.0),
        "frames": c.frame_rate.frame_at(CompTime(c.duration.0)),
        "background": c.background.0,
        "node_graph": c.graph.is_some(),
        "layers": c.layers.len(),
    })
}

fn kind_name(kind: &LayerKind) -> &'static str {
    match kind {
        LayerKind::Footage { .. } => "footage",
        LayerKind::Solid { .. } => "solid",
        LayerKind::Precomp { .. } => "precomp",
        LayerKind::Text { .. } => "text",
        LayerKind::Camera { .. } => "camera",
        LayerKind::Sequence { .. } => "sequence",
        LayerKind::Adjustment => "adjustment",
        LayerKind::Null => "null",
        LayerKind::Shape { .. } => "shape",
        LayerKind::Light { .. } => "light",
        LayerKind::Model { .. } => "model",
        LayerKind::Mesh { .. } => "mesh",
    }
}

fn layer_json(comp: &Composition, layer: &Layer) -> Value {
    layer_json_at(comp.layers.iter().position(|l| l.id == layer.id), layer)
}

fn layer_json_at(index: Option<usize>, layer: &Layer) -> Value {
    let s = &layer.switches;
    let two_node = match &layer.kind {
        LayerKind::Camera { options, .. } => Some(options.two_node),
        _ => None,
    };
    json!({
        "id": layer.id,
        "name": layer.name,
        "kind": kind_name(&layer.kind),
        "index": index,
        "parent": layer.parent,
        "in": exact(layer.in_point.0),
        "out": exact(layer.out_point.0),
        "start_offset": exact(layer.start_offset.0),
        "three_d": s.three_d,
        "after_effects_order": layer.transform.after_effects_order,
        "curved_path": !layer.transform.motion_path.is_straight(),
        "switches": {
            "visible": s.visible,
            "audible": s.audible,
            "solo": s.solo,
            "locked": s.locked,
            "shy": s.shy,
            "guide": s.guide,
            "motion_blur": s.motion_blur,
            "fx": s.fx,
            "accepts_lights": s.accepts_lights,
            "collapse": s.collapse,
            "effect_room": s.effect_room,
        },
        "two_node": two_node,
    })
}

fn layer_now(store: &DocumentStore, comp: Uuid, id: Uuid) -> Result<Value, ScriptError> {
    let doc = store.snapshot();
    let comp = doc
        .comp(comp)
        .ok_or_else(|| ScriptError::Failed("The comp went away.".into()))?;
    let layer = find_layer(comp, &id.to_string())?;
    Ok(layer_json(comp, layer))
}

fn project_info(host: &dyn Host, _: NoArgs) -> Result<Value, ScriptError> {
    let store = host.store();
    let doc = store.snapshot();
    let comps = doc
        .items
        .iter()
        .filter(|i| matches!(i, ProjectItem::Composition(_)))
        .count();
    let mut answer = json!({
        "path": host.path(),
        "unsaved": host.unsaved(),
        "items": doc.items.len(),
        "comps": comps,
        "can_undo": store.can_undo(),
        "can_redo": store.can_redo(),
    });
    if let (Value::Object(answer), Value::Object(settings)) =
        (&mut answer, project::settings_json(&doc))
    {
        answer.extend(settings);
    }
    Ok(answer)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveArgs {
    path: Option<PathBuf>,
}

fn project_save(host: &dyn Host, reach: Option<&Reach>, a: SaveArgs) -> Result<Value, ScriptError> {
    let path = a.path.as_deref().map(reach::plain).transpose()?;
    let path = match reach {
        Some(reach) => reach.save(host, path)?,
        None => path.map(Path::to_path_buf),
    };
    let path = host.save(path.as_deref())?;
    Ok(json!({ "path": path }))
}

fn undo(host: &dyn Host, _: NoArgs, back: bool) -> Result<Value, ScriptError> {
    let store = host.store();
    let moved = if back { store.undo()? } else { store.redo()? };
    Ok(json!({ "done": moved.is_some() }))
}
