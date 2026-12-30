use lumit_core::anim::{Animation, Property};
use lumit_core::edits;
use lumit_core::group::order::GroupOrder;
use lumit_core::model::{
    Composition, Layer, LayerKind, LightDef, LinearColour, TextDocument, TransformGroup,
};
use lumit_core::ops::Op;
use serde::Deserialize;
use serde_json::{json, Map, Value};

use super::layers::AddKind;
use super::{bad, commit, find_comp, find_layer, layer_now};
use crate::{Host, ScriptError};

/// Lay `patch` over `onto` as JSON Merge Patch (RFC 7386) does: objects merge
/// key by key, null takes a key away, and anything else replaces. One more
/// rule for a .lum file's choices, the only keys that start with a capital:
/// `{"Keyframed": [...]}` over `{"Static": 1}` replaces it, where merging
/// would leave both.
fn merge(onto: &mut Value, patch: Value) {
    let Value::Object(patch) = patch else {
        *onto = patch;
        return;
    };
    let other_choice = patch.len() == 1
        && patch.keys().all(|k| k.starts_with(char::is_uppercase))
        && onto
            .as_object()
            .is_some_and(|o| patch.keys().all(|k| !o.contains_key(k)));
    if other_choice || !onto.is_object() {
        *onto = json!({});
    }
    if let Value::Object(onto) = onto {
        for (key, value) in patch {
            if value.is_null() {
                onto.remove(&key);
            } else {
                merge(onto.entry(key).or_insert(Value::Null), value);
            }
        }
    }
}

pub(super) fn patched<T: serde::Serialize + serde::de::DeserializeOwned>(
    value: &T,
    patch: Value,
    what: &str,
) -> Result<T, ScriptError> {
    let mut json = serde_json::to_value(value).map_err(|e| ScriptError::Failed(e.to_string()))?;
    merge(&mut json, patch);
    serde_json::from_value(json).map_err(|e| bad(format!("{what}: {e}.")))
}

/// A new text, shape, adjustment or light layer, made as the app's own menu
/// makes it. The other kinds are made where `layer.add` makes them.
pub(super) fn fresh(comp: &Composition, kind: AddKind) -> Option<Layer> {
    let (w, h) = (f64::from(comp.width), f64::from(comp.height));
    let (name, kind, transform) = match kind {
        AddKind::Text => (
            "Text",
            LayerKind::Text {
                document: TextDocument {
                    text: "Text".into(),
                    expression: None,
                    keys: None,
                    number: None,
                    size: 72.0,
                    fill: LinearColour([1.0, 1.0, 1.0, 1.0]),
                    path: None,
                    path_offset: Property::zero(),
                    animators: Vec::new(),
                    style: Box::new(lumit_core::text::TextStyle {
                        kerning: lumit_core::text::Kerning::Metrics,
                        ..Default::default()
                    }),
                    paragraph: Default::default(),
                    captions: None,
                    extra: Map::new(),
                },
            },
            TransformGroup {
                position_x: Property::fixed(w * 0.5),
                position_y: Property::fixed(h * 0.5),
                ..TransformGroup::default()
            },
        ),
        AddKind::Adjustment => (
            "Adjustment",
            LayerKind::Adjustment,
            edits::centred_transform(w, h, comp.width, comp.height),
        ),
        // Drawn in comp pixels: its fields give the contents.
        AddKind::Shape => (
            "Shape",
            LayerKind::Shape {
                contents: Vec::new(),
            },
            TransformGroup::default(),
        ),
        AddKind::Light => (
            "Point light",
            LayerKind::Light {
                light: Box::new(LightDef {
                    size: [Property::fixed(w * 0.2), Property::fixed(h * 0.2)],
                    two_node: true,
                    point_of_interest: [
                        Property::fixed(w * 0.5),
                        Property::fixed(h * 0.5),
                        Property::zero(),
                    ],
                    ..LightDef::default()
                }),
            },
            TransformGroup {
                position_x: Property::fixed(w * 0.4),
                position_y: Property::fixed(h * 0.35),
                position_z: Property::fixed(-w * 0.35),
                ..TransformGroup::default()
            },
        ),
        _ => return None,
    };
    Some(edits::base_layer(
        name.into(),
        kind,
        comp.duration.0,
        transform,
    ))
}

/// `layer` with `fields` laid over it. A text layer whose fields leave its
/// anchor alone turns about the middle of its words, as the app's do, in the
/// larger box it draws in once it has animators.
pub(super) fn with_fields(
    layer: Layer,
    fields: Option<Map<String, Value>>,
) -> Result<(Layer, Vec<String>), ScriptError> {
    let Some(fields) = fields else {
        let warnings = font_warning(&layer).into_iter().collect();
        return Ok((centred(layer, false), warnings));
    };
    if fields.contains_key("id") {
        return Err(bad("A layer keeps its id."));
    }
    let anchored = sets_anchor(&fields);
    let (layer, warnings) = checked(&layer, fields)?;
    Ok((centred(layer, anchored), warnings))
}

fn checked(old: &Layer, fields: Map<String, Value>) -> Result<(Layer, Vec<String>), ScriptError> {
    let before = serde_json::to_value(old).map_err(|e| ScriptError::Failed(e.to_string()))?;
    let mut after = before.clone();
    merge(&mut after, Value::Object(fields.clone()));
    keep_own_values(&before, &mut after);
    let layer: Layer =
        serde_json::from_value(after.clone()).map_err(|e| bad(format!("Fields: {e}.")))?;
    let mut fields = fields;
    if let Some(camera) = fields.remove(lumit_core::precomp_camera::FIELD) {
        if !camera.is_null()
            && (!matches!(layer.kind, LayerKind::Precomp { .. })
                || lumit_core::precomp_camera::selected(&layer).is_none())
        {
            return Err(bad("A Precomp layer takes a Camera layer id or null."));
        }
    }
    let mut warnings = Vec::new();
    unknown(
        Some(&before),
        &fields,
        &after,
        &mut Vec::new(),
        &mut warnings,
    );
    faults(
        &Value::Object(fields),
        &after,
        &mut Vec::new(),
        &mut warnings,
    );
    warnings.extend(font_warning(&layer));
    Ok((layer, warnings))
}

fn keep_own_values(before: &Value, after: &mut Value) {
    use lumit_core::expression::script::SLOT_KEY;
    let written = after
        .pointer("/animation/Expression")
        .and_then(Value::as_str)
        .filter(|_| after.pointer("/expr/value").is_none())
        .map(str::to_owned);
    if let Some(text) = written {
        let was = match before.as_f64() {
            Some(number) => Some(Property::fixed(number)),
            None => serde_json::from_value::<Property>(before.clone()).ok(),
        };
        if let (Some(mut was), Some(after)) = (was, after.as_object_mut()) {
            was.set_animation(Animation::Expression(text));
            let note = was.extra.remove(SLOT_KEY);
            let kept = after.entry(SLOT_KEY).or_insert_with(|| json!({}));
            if let (Some(Value::Object(note)), Some(kept)) = (note, kept.as_object_mut()) {
                for (key, value) in note.into_iter().filter(|(key, _)| key != "language") {
                    kept.entry(key).or_insert(value);
                }
            }
        }
        return;
    }
    match (before, after) {
        (Value::Object(before), Value::Object(after)) => {
            for (key, value) in after {
                if let Some(before) = before.get(key) {
                    keep_own_values(before, value);
                }
            }
        }
        (Value::Array(before), Value::Array(after)) => {
            for (i, value) in after.iter_mut().enumerate() {
                let same = match value.get("id") {
                    Some(id) => before.iter().find(|b| b.get("id") == Some(id)),
                    None => before.get(i),
                };
                if let Some(before) = same {
                    keep_own_values(before, value);
                }
            }
        }
        _ => {}
    }
}

fn unknown(
    before: Option<&Value>,
    patch: &Map<String, Value>,
    after: &Value,
    path: &mut Vec<String>,
    out: &mut Vec<String>,
) {
    for (key, value) in patch.iter().filter(|(_, v)| !v.is_null()) {
        let had = before.and_then(|b| b.get(key));
        path.push(key.clone());
        if is_note(after, path) {
            path.pop();
            continue;
        }
        if had.is_none() && kept_as_unknown(after, path) {
            let mut line = format!(
                "{} is not a field Lumit knows, so it was kept but does nothing.",
                path.join(".")
            );
            if let Some(near) = near(path, value) {
                line.push_str(&format!(" The likely one is {near}."));
            }
            out.push(line);
        } else if let Value::Object(inner) = value {
            unknown(had, inner, after, path, out);
        }
        path.pop();
    }
}

fn pointer_of(path: &[String]) -> String {
    path.iter()
        .map(|k| format!("/{}", k.replace('~', "~0").replace('/', "~1")))
        .collect()
}

fn is_note(after: &Value, path: &[String]) -> bool {
    let Some((key, parent)) = path.split_last() else {
        return false;
    };
    key == lumit_core::expression::script::SLOT_KEY
        && after
            .pointer(&pointer_of(parent))
            .is_some_and(|p| p.get("animation").is_some() || p.get("expression").is_some())
}

pub(super) fn faults(patch: &Value, after: &Value, path: &mut Vec<String>, out: &mut Vec<String>) {
    match patch {
        Value::Object(map) => {
            if let Some(text) = map
                .get("animation")
                .and_then(|a| a.get("Expression"))
                .and_then(Value::as_str)
            {
                if let Some(note) = after.as_object() {
                    let language = lumit_core::expression::script::Language::of(note);
                    if let Some(why) = lumit_core::expression::read::fault(language, text) {
                        out.push(format!(
                            "The expression at {} does not read: {why}.",
                            path.join(".")
                        ));
                    }
                }
            }
            for (key, value) in map {
                if matches!(key.as_str(), "vertices" | "path_keys" | "Keyframed") {
                    continue;
                }
                path.push(key.clone());
                faults(value, &after[key], path, out);
                path.pop();
            }
        }
        Value::Array(list) => {
            for (i, value) in list.iter().enumerate() {
                path.push(i.to_string());
                faults(value, &after[i], path, out);
                path.pop();
            }
        }
        _ => {}
    }
}

pub(super) fn writes_expression(fields: &Map<String, Value>) -> bool {
    let Some(kind) = fields.get("kind") else {
        return false;
    };
    kind.pointer("/Shape/contents").is_some()
        || kind
            .pointer("/Text/document")
            .is_some_and(|doc| doc.get("expression").is_some() || doc.get("expr").is_some())
}

pub(super) fn expression_warnings(
    store: &lumit_core::store::DocumentStore,
    comp: uuid::Uuid,
    id: uuid::Uuid,
    out: &mut Vec<String>,
) {
    use lumit_core::expression::{self, script::Language, ExpressionContext};
    let doc = store.snapshot();
    let Some(layer) = doc
        .comp(comp)
        .and_then(|c| c.layers.iter().find(|l| l.id == id))
    else {
        return;
    };
    let context = std::sync::Arc::new(ExpressionContext {
        document: doc.clone(),
        comp: Some(comp),
        layer: Some(id),
        comp_time: layer.in_point.0.to_f64(),
        current_depth: 0,
        inputs: None,
    });
    match &layer.kind {
        LayerKind::Text { document } => {
            if let Some(text) = &document.expression {
                if let Err(why) =
                    expression::evaluate_text(Language::of(&document.extra), text, Some(context))
                {
                    out.push(format!(
                        "kind.Text.document.expression failed at the in point: {why}."
                    ));
                }
            }
        }
        LayerKind::Shape { contents } => {
            if let Ok(entries) = serde_json::to_value(contents) {
                failing_numbers(&entries, &mut Vec::new(), &context, out);
            }
            for item in lumit_core::shape::modifier::items(contents) {
                if let Some(text) = &item.path_expression {
                    if let Err(why) = expression::path::evaluate(text, &context) {
                        out.push(format!(
                            "{}.path_expression failed at the in point: {why}.",
                            item.name
                        ));
                    }
                }
            }
        }
        _ => {}
    }
}

fn failing_numbers(
    value: &Value,
    path: &mut Vec<String>,
    context: &std::sync::Arc<lumit_core::expression::ExpressionContext>,
    out: &mut Vec<String>,
) {
    use lumit_core::expression::{fault_in, read, script::Language, script::Slot};
    match value {
        Value::Object(map) => {
            let text = value.pointer("/animation/Expression");
            if let Some(text) = text.and_then(Value::as_str) {
                let language = Language::of(map);
                if read::fault(language, text).is_some() {
                    return;
                }
                let context = Some(context.clone());
                if let Some(why) = fault_in(language, text, context, Slot::read(map), None, None) {
                    out.push(format!("{} failed at the in point: {why}.", path.join(".")));
                }
                return;
            }
            let named = map.get("name").and_then(Value::as_str);
            let mut path = named.map_or_else(|| path.clone(), |name| vec![name.to_owned()]);
            for (key, value) in map {
                path.push(key.clone());
                failing_numbers(value, &mut path, context, out);
                path.pop();
            }
        }
        Value::Array(list) => {
            for (i, value) in list.iter().enumerate() {
                path.push(i.to_string());
                failing_numbers(value, path, context, out);
                path.pop();
            }
        }
        _ => {}
    }
}

fn kept_as_unknown(after: &Value, path: &[String]) -> bool {
    let pointer = pointer_of(path);
    [json!("?"), json!({ "?": null })].into_iter().all(|probe| {
        let mut v = after.clone();
        if let Some(slot) = v.pointer_mut(&pointer) {
            *slot = probe;
        }
        serde_json::from_value::<Layer>(v).is_ok()
    })
}

fn near(path: &[String], value: &Value) -> Option<String> {
    let (key, parent) = path.split_last()?;
    let at = |name: &str| {
        let mut p = parent.to_vec();
        p.push(name.to_owned());
        p.join(".")
    };
    match key.as_str() {
        "font" | "font_family" | "fontFamily" if parent.last().is_some_and(|p| p == "document") => {
            Some(format!("{} and {}", at("style.family"), at("style.face")))
        }
        "font" | "font_family" | "fontFamily" => {
            Some(format!("{} and {}", at("family"), at("face")))
        }
        "font_style" | "fontStyle" | "weight" => Some(at("face")),
        "font_size" | "fontSize" => Some(at("size")),
        "size" | "fill" | "text" if parent.last().is_some_and(|p| p == "style") => {
            let mut p = parent[..parent.len() - 1].to_vec();
            p.push(key.clone());
            Some(p.join("."))
        }
        _ if parent.last().is_some_and(|p| p == "document") => {
            serde_json::from_value::<lumit_core::text::TextStyle>(json!({ key.as_str(): value }))
                .ok()
                .filter(|style| !style.extra.contains_key(key.as_str()))
                .map(|_| format!("{}.{key}", at("style")))
        }
        _ => None,
    }
}

fn font_warning(layer: &Layer) -> Option<String> {
    let LayerKind::Text { document } = &layer.kind else {
        return None;
    };
    let (family, face) = (&document.style.family, &document.style.face);
    if !lumit_text::fonts::installed(family, "") {
        Some(format!(
            "The font {family} is not installed here, so the words are drawn in Inter."
        ))
    } else if !lumit_text::fonts::installed(family, face) {
        Some(format!(
            "{family} has no face called {face} here, so another of its faces is drawn."
        ))
    } else {
        None
    }
}

fn sets_anchor(fields: &Map<String, Value>) -> bool {
    fields
        .get("transform")
        .and_then(Value::as_object)
        .is_some_and(|t| t.contains_key("anchor_x") || t.contains_key("anchor_y"))
}

/// A text layer written with new words, style or animators keeps its words
/// where they were, as the app's own text edits do. The first animator grows
/// the box the words are drawn in, so without this they would jump.
fn kept_in_place(comp: &Composition, old: &Layer, mut layer: Layer) -> (Layer, Vec<Op>) {
    let (LayerKind::Text { document: before }, LayerKind::Text { document: after }) =
        (&old.kind, &layer.kind)
    else {
        return (layer, Vec::new());
    };
    let shift = lumit_text::restyle::shift(before, after);
    let mut ops = Vec::new();
    for (id, prop, p) in lumit_text::restyle::moves(comp, old.id, shift) {
        match layer.transform.get_mut(prop).filter(|_| id == old.id) {
            Some(slot) => *slot = p,
            None => ops.push(Op::SetTransformProperty {
                comp: comp.id,
                layer: id,
                prop,
                animation: p.animation,
            }),
        }
    }
    (layer, ops)
}

fn centred(mut layer: Layer, anchored: bool) -> Layer {
    if let (false, LayerKind::Text { document }) = (anchored, &layer.kind) {
        let line = lumit_text::layout(
            &lumit_text::TextBlock::of(document, &document.text),
            !document.animators.is_empty(),
        );
        layer.transform.anchor_x = Property::fixed(f64::from(line.width) * 0.5);
        layer.transform.anchor_y = Property::fixed(f64::from(line.height) * 0.5);
    }
    layer
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ReadArgs {
    comp: String,
    layer: String,
}

pub(super) fn layer_read(host: &dyn Host, a: ReadArgs) -> Result<Value, ScriptError> {
    let doc = host.store().snapshot();
    let layer = find_layer(find_comp(&doc, &a.comp)?, &a.layer)?;
    serde_json::to_value(layer).map_err(|e| ScriptError::Failed(e.to_string()))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LayerWriteArgs {
    comp: String,
    layer: String,
    fields: Map<String, Value>,
    #[serde(default)]
    recentre: bool,
}

/// The layer taken out and put back changed, in its own place and with its
/// own id, so mattes, parents and links to it still find it. One undo step.
pub(super) fn layer_write(host: &dyn Host, a: LayerWriteArgs) -> Result<Value, ScriptError> {
    let store = host.store();
    let doc = store.snapshot();
    let comp = find_comp(&doc, &a.comp)?;
    let old = find_layer(comp, &a.layer)?;
    if a.fields.contains_key("id") {
        return Err(bad("A layer keeps its id."));
    }
    let retimed = a.fields.get("retime").is_some_and(|value| !value.is_null());
    if retimed && matches!(old.kind, LayerKind::Sequence { .. }) {
        return Err(bad("Each clip on a Sequence layer has its own Retime."));
    }
    let anchored = sets_anchor(&a.fields);
    if a.recentre && (anchored || !matches!(old.kind, LayerKind::Text { .. })) {
        return Err(bad(
            "recentre is for a text layer whose fields leave its anchor alone.",
        ));
    }
    let check = writes_expression(&a.fields);
    let (layer, mut warnings) = checked(old, a.fields)?;
    let (layer, children) = if a.recentre {
        (centred(layer, false), Vec::new())
    } else if anchored {
        (layer, Vec::new())
    } else {
        kept_in_place(comp, old, layer)
    };
    let mut ops =
        GroupOrder::replace(comp, old.id, layer).map_err(|e| ScriptError::Failed(e.to_string()))?;
    ops.extend(children);
    commit(store, ops)?;
    let mut answer = layer_now(store, comp.id, old.id)?;
    if check {
        expression_warnings(store, comp.id, old.id, &mut warnings);
    }
    if !warnings.is_empty() {
        answer["warnings"] = json!(warnings);
    }
    Ok(answer)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CompWriteArgs {
    comp: String,
    fields: Map<String, Value>,
}

pub(super) fn comp_write(host: &dyn Host, a: CompWriteArgs) -> Result<Value, ScriptError> {
    let store = host.store();
    let doc = store.snapshot();
    let comp = find_comp(&doc, &a.comp)?;
    let mut ops = Vec::new();
    for (key, patch) in a.fields {
        ops.push(match key.as_str() {
            "motion_blur" => Op::SetCompMotionBlur {
                comp: comp.id,
                motion_blur: patched(&comp.motion_blur, patch, "motion_blur")?,
            },
            "lighting" => Op::SetCompLighting {
                comp: comp.id,
                lighting: patched(&comp.lighting, patch, "lighting")?,
            },
            "blending" => Op::SetCompBlending {
                comp: comp.id,
                blending: patched(&comp.blending, patch, "blending")?,
            },
            "graph" => Op::SetCompGraph {
                comp: comp.id,
                graph: Box::new(
                    patched(&comp.graph, patch, "graph")?
                        .ok_or_else(|| bad("A comp's graph cannot be taken away here."))?,
                ),
            },
            "work_area" => Op::SetWorkArea {
                comp: comp.id,
                work_area: patched(&comp.work_area, patch, "work_area")?,
            },
            "master_volume_db" => Op::SetMasterVolume {
                comp: comp.id,
                db: patched(&comp.master_volume_db, patch, "master_volume_db")?,
            },
            "master_keys" => Op::SetMasterAutomation {
                comp: comp.id,
                keys: patched(&comp.master_keys, patch, "master_keys")?,
            },
            "loudness_target" => Op::SetLoudnessTarget {
                comp: comp.id,
                target: patched(&comp.loudness_target, patch, "loudness_target")?,
            },
            "start_timecode" => Op::SetCompStart {
                comp: comp.id,
                start: patched(&comp.start_timecode(), patch, "start_timecode")?,
                trimmed: None,
            },
            _ => {
                return Err(bad(format!(
                    "comp.write sets {}, not {key}.",
                    COMP_FIELDS.join(", ")
                )))
            }
        });
    }
    commit(store, ops)?;
    let doc = store.snapshot();
    Ok(comp_fields(find_comp(&doc, &comp.id.to_string())?))
}

const COMP_FIELDS: &[&str] = &[
    "motion_blur",
    "lighting",
    "blending",
    "graph",
    "work_area",
    "master_volume_db",
    "master_keys",
    "loudness_target",
    "start_timecode",
];

pub(super) fn comp_fields(comp: &Composition) -> Value {
    json!({
        "motion_blur": comp.motion_blur,
        "lighting": comp.lighting,
        "blending": comp.blending,
        "graph": comp.graph,
        "work_area": comp.work_area,
        "master_volume_db": comp.master_volume_db,
        "master_keys": comp.master_keys,
        "loudness_target": comp.loudness_target,
        "start_timecode": comp.start_timecode(),
    })
}
