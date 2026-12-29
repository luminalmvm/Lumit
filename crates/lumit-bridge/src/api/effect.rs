//! One effect instance as the Effect controls panel reads and edits it, and the
//! parameter value type that carries every kind of parameter across the seam.
//!
//! # In plain terms
//!
//! An effect has parameters, and they are not all numbers: a blur has a radius
//! (a number), a fill has a colour, a tile has a centre point, a glow has an
//! on/off switch, a noise has a random seed, a dropdown has a chosen option, a
//! displacement map has a file, and a depth blur points at another layer. Any of
//! the number-shaped ones may also be *animated* — following a curve of
//! keyframes instead of holding one value.
//!
//! [`BridgeEffectValue`] is one type that can be any of those things, so the
//! panel can read a parameter without knowing in advance which kind it is, and
//! write it back without flattening it. Its rule is that reading and writing are
//! exact inverses: whatever comes out can go straight back in and the document is
//! unchanged. That is what lets the panel treat "read the value, change one
//! field, write it" as safe — the ordinary way every control in it works.

use std::sync::Arc;

use flutter_rust_bridge::frb;
use lumit_core::fx::registry::installed::Definition;
use lumit_core::{
    anim::{Animation, Keyframe, Property, SideInterp},
    expression::ExpressionContext,
    model::{EffectInstance, EffectParam, EffectValue, FileParam},
    time::Rational,
};
use serde_json::json;
use uuid::Uuid;

use crate::api::{
    layer::{BridgeTransformProp, LayerReference},
    shader_fault::{BridgeShaderFault, BridgeShaderGraphError},
    BridgeError,
};
use crate::effect_seed;
use crate::frb_generated::StreamSink;

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeEffectInfo {
    pub name: String,
    pub label: String,
    pub category: String,
    pub category_label: String,
    pub namespace: String,
    pub inputs: Vec<crate::api::graph::BridgePort>,
    pub outputs: Vec<crate::api::graph::BridgePort>,
    pub other_names: Vec<String>,
}

#[frb(sync)]
pub fn list_effects() -> Vec<BridgeEffectInfo> {
    catalogue(|category, name| {
        category != lumit_core::fx::schema::FxCategory::Compositing
            && name != lumit_core::comp_graph::NODE_GRAPH
    })
    .into_iter()
    .filter(|entry| entry.name != "custom_controls")
    .filter(|entry| !browser::switched_off(&entry.name))
    .filter(|entry| entry.name != lumit_core::fx::effects::template::MATCH_NAME)
    .filter(|entry| entry.name != lumit_core::fx::effects::grade_group::GRADE_GROUP)
    .collect()
}

#[frb(sync)]
pub fn list_graph_nodes() -> Vec<BridgeEffectInfo> {
    use lumit_core::fx::schema::FxCategory;
    catalogue(|category, name| {
        category.is_driver()
            || category == FxCategory::Compositing
            || name == lumit_core::comp_graph::NODE_GRAPH
    })
    .into_iter()
    .filter(|entry| lumit_core::comp_graph::offered_in_graph(&entry.name))
    .collect()
}

#[frb(sync)]
pub fn list_styles() -> Vec<BridgeStyleInfo> {
    lumit_core::fx::styles::STYLE_DEFS
        .builtins()
        .map(|def| BridgeStyleInfo {
            name: def.schema().match_name.to_owned(),
            label: def.schema().label.to_owned(),
            offered: !lumit_core::fx::styles::UNRENDERED.contains(&def.schema().match_name),
        })
        .collect()
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeStyleInfo {
    pub name: String,
    pub label: String,
    pub offered: bool,
}

#[frb(sync)]
pub fn list_drivers() -> Vec<BridgeEffectInfo> {
    catalogue(|category, _| category.is_driver())
}

pub const NAMESPACE_BUILTIN: &str = "builtin";
/// An entry that came out of an OFX plugin on this machine (docs/12 §2.6).
pub const NAMESPACE_OFX: &str = "ofx";
/// An LFX effect an installed extension carries.
pub const NAMESPACE_LFX: &str = "lfx";
/// An entry that came out of an **audio plugin** — CLAP or VST3, told apart
/// only by the match name's own prefix (AP5). One value for both
/// standards because the browser draws them the same: one Audio plugins
/// group, one switch-off command, one provenance line.
pub const NAMESPACE_AUDIO: &str = "audio";

mod catalogue;

mod browser;
mod instance;
mod lanes;
mod parameters;
pub(super) mod sampling;
mod shader;
mod values;

use browser::badge_of;
use parameters::{
    animation_of, bridge_derived_param, bridge_params, derived_params_of, fill_derived,
};
use sampling::{sample_at, seconds_of};
use shader::shader_error;
use values::hard_bounds;

pub(crate) mod read;
mod scan;
use catalogue::catalogue;

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BridgePluginScan {
    pub late: u32,
    pub newly_silent: bool,
    pub registered: Vec<String>,
    pub skipped: Vec<String>,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeScanStage {
    Extensions,
    Effects,
    Audio,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeScanProgress {
    pub stage: BridgeScanStage,
    pub bundle: String,
    pub effect: String,
    pub done: u32,
    pub total: u32,
}

pub fn rescan_plugins(
    progress: Option<StreamSink<BridgeScanProgress>>,
    again: bool,
) -> BridgePluginScan {
    scan::run(progress, again)
}

static SILENT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn finish_plugin_scan() -> BridgePluginScan {
    scan::finish()
}

#[frb(sync)]
pub fn set_plugin_enabled(effect: String, enabled: bool) -> Result<(), BridgeError> {
    let audio = lumit_core::fx::builtins::audio_plugin_id(&effect);
    let identifier = match (
        effect.strip_prefix(lumit_core::fx::builtins::OFX_MATCH_PREFIX),
        audio,
    ) {
        (Some(ofx), _) => {
            lumit_ofx::discover::set_enabled(ofx, enabled);
            ofx
        }
        (_, Some(plugin)) => {
            lumit_aplug::ipc::broker::set_enabled(plugin, enabled);
            plugin
        }
        _ => return Ok(()),
    };
    lumit_project::plugins::PluginPrefs::update_default(|prefs| {
        prefs.set_enabled(identifier, enabled);
    })
    .map(|_| ())
    .map_err(|_| BridgeError::WriteFailed)
}

#[frb(sync)]
pub fn plugin_messages() -> Vec<String> {
    lumit_ofx::host::state()
        .take_messages()
        .into_iter()
        .map(|message| message.text)
        .filter(|text| !text.is_empty())
        .collect()
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgePresetInfo {
    pub name: String,
    pub path: String,
    pub group: String,
    pub keyed: bool,
    pub audio_only: Option<bool>,
    pub has_animators: Option<bool>,
}

#[frb(sync)]
pub fn list_presets() -> Vec<BridgePresetInfo> {
    let extension = lumit_core::preset::PRESET_EXTENSION;
    let mut presets: Vec<BridgePresetInfo> = lumit_project::presets_dir()
        .map(|dir| presets_in(&dir, extension))
        .unwrap_or_default();
    if let Some(dir) = crate::api::presets::shipped_dir() {
        presets.extend(presets_in(&dir, extension));
    }
    presets
}

#[frb(sync)]
pub fn list_node_groups() -> Vec<BridgePresetInfo> {
    lumit_project::presets_dir()
        .map(|dir| presets_in(&dir, lumit_core::preset::GROUP_EXTENSION))
        .unwrap_or_default()
}

#[frb(sync)]
pub fn list_graph_groups() -> Vec<BridgePresetInfo> {
    lumit_project::presets_dir()
        .map(|dir| presets_in(&dir, lumit_core::preset::COMP_GROUP_EXTENSION))
        .unwrap_or_default()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeSavedGroupDetails {
    pub name: String,
    pub description: String,
    pub colour: u32,
    pub shelf: bool,
}

#[frb(sync)]
pub fn edit_saved_group(
    path: String,
    to: String,
    details: BridgeSavedGroupDetails,
) -> Result<(), BridgeError> {
    let (from, to) = (std::path::Path::new(&path), std::path::Path::new(&to));
    if to.exists() && std::fs::canonicalize(to).ok() != std::fs::canonicalize(from).ok() {
        return Err(BridgeError::InvalidPreset);
    }
    let text = std::fs::read_to_string(from).map_err(|_| BridgeError::InvalidPreset)?;
    let mut saved: serde_json::Value =
        serde_json::from_str(&text).map_err(|_| BridgeError::InvalidPreset)?;
    let fields = saved.as_object_mut().ok_or(BridgeError::InvalidPreset)?;
    fields.insert("name".to_owned(), details.name.into());
    fields.insert("description".to_owned(), details.description.into());
    fields.insert("colour".to_owned(), details.colour.into());
    fields.insert("shelf".to_owned(), details.shelf.into());
    let text = serde_json::to_string_pretty(&saved).map_err(|_| BridgeError::InvalidPreset)?;
    lumit_ingress::files::write_whole(from, text.as_bytes())
        .and_then(|()| std::fs::rename(from, to))
        .map_err(|_| BridgeError::InvalidPreset)
}

pub fn read_effect_preset(path: String) -> Result<String, BridgeError> {
    let path = std::path::Path::new(&path);
    if !lumit_import::is_ffx(path) {
        return std::fs::read_to_string(path).map_err(|_| BridgeError::InvalidPreset);
    }
    let (effects, _report) =
        lumit_import::open_ffx(path).map_err(|_| BridgeError::InvalidPreset)?;
    let name = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    lumit_core::preset::to_json(&name, &effects).map_err(|_| BridgeError::InvalidPreset)
}

#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BridgeFfxImport {
    pub imported: u32,
    pub skipped: u32,
}

pub fn import_ffx_presets(folder: String) -> Result<BridgeFfxImport, BridgeError> {
    let library = lumit_project::presets_dir().ok_or(BridgeError::InvalidPreset)?;
    std::fs::create_dir_all(&library).map_err(|_| BridgeError::InvalidPreset)?;
    Ok(crate::api::presets::import_ffx_into(
        std::path::Path::new(&folder),
        &library,
    ))
}

#[frb(sync)]
pub fn presets_dir_path() -> Option<String> {
    let dir = lumit_project::presets_dir()?;
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir.to_string_lossy().into_owned())
}

#[frb(ignore)]
pub(crate) fn presets_in(dir: &std::path::Path, extension: &str) -> Vec<BridgePresetInfo> {
    browser::presets_in(dir, extension)
}

#[frb(sync)]
pub fn sample_scalar(scalar: BridgeScalar, time: BridgeRational) -> f64 {
    sample_at(scalar, seconds_of(time))
}

#[frb(sync)]
pub fn sample_scalars(scalars: Vec<BridgeScalar>, time: BridgeRational) -> Vec<f64> {
    let seconds = seconds_of(time);
    scalars
        .into_iter()
        .map(|scalar| sample_at(scalar, seconds))
        .collect()
}

#[frb(sync)]
pub fn sample_scalars_and_turns(
    scalars: Vec<BridgeScalar>,
    turns: Vec<BridgeScalar>,
    time: BridgeRational,
) -> Vec<f64> {
    sampling::sample_scalars_and_turns(scalars, turns, time)
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub enum BridgeExpressionRow {
    Transform(BridgeTransformProp),
    Effect { effect: Uuid, param: String },
}

#[frb(sync)]
pub fn sample_scalar_with_context(
    scalar: BridgeScalar,
    time: BridgeRational,
    layer: LayerReference,
    held: Option<BridgeScalar>,
    row: Option<BridgeExpressionRow>,
) -> f64 {
    sampling::sample_scalar_with_context(scalar, time, layer, held, row)
}

#[frb(sync)]
pub fn expression_fault(
    expression: String,
    language: BridgeExpressionLanguage,
    time: BridgeRational,
    layer: LayerReference,
    held: Option<BridgeScalar>,
    row: Option<BridgeExpressionRow>,
) -> Option<String> {
    sampling::expression_fault(expression, language, time, layer, held, row)
}

pub(crate) fn document_for(layer: &LayerReference) -> Option<Arc<lumit_core::model::Document>> {
    let project = crate::api::state::lookup::project(layer.project_id).ok()?;
    let state = project.read().ok()?;
    Some(state.store.snapshot())
}

pub mod samples;

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeParamInfo {
    pub id: String,
    pub label: String,
    pub kind: BridgeParamKind,
    pub unit: BridgeUnit,
    pub derived: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BridgeUnsetMask {
    FirstMask,
    FirstPath,
    Nothing,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub enum BridgeParamKind {
    Float {
        default: f64,
        slider_min: f64,
        slider_max: f64,
        hard_min: Option<f64>,
        hard_max: Option<f64>,
    },
    Int {
        default: i64,
        slider_min: i64,
        slider_max: i64,
        hard_min: Option<i64>,
        hard_max: Option<i64>,
    },
    Angle {
        default: f64,
        dial_step: f64,
    },
    Choice {
        options: Vec<String>,
        default: u32,
        dividers_after: Vec<u32>,
    },
    Bool {
        default: bool,
    },
    Colour {
        default: Vec<f64>,
        min: f64,
        max: f64,
    },
    Seed,
    File {
        filter: Vec<String>,
        filter_name: String,
    },
    ColourName {
        role: BridgeColourNameRole,
    },
    Text {
        default: String,
    },
    Layer,
    Clip,
    MaskPath {
        unset: BridgeUnsetMask,
    },
    Curve {
        default: Vec<Vec<f32>>,
    },
    Shape,
    Gradient {
        from: String,
        to: String,
        max: f64,
    },
    Slider {
        default: f64,
        min: f64,
        max: f64,
        log: bool,
    },
    Action,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeColourNameRole {
    Space,
    Display,
    View,
    Look,
    Config,
}

#[frb(sync)]
pub fn list_parameters(effect: String) -> Vec<BridgeParamInfo> {
    let Some(def) = Definition::get(&effect) else {
        return Vec::new();
    };
    bridge_params(def.params())
}

#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeUnit {
    Raw,
    Percent,
    Px,
    Degrees,
    Seconds,
    Frames,
    PerSecond,
}

#[frb(ignore)]
pub(crate) fn bridge_unit(unit: lumit_core::fx::params::Unit) -> BridgeUnit {
    use lumit_core::fx::params::Unit as U;
    match unit {
        U::Percent => BridgeUnit::Percent,
        U::Px => BridgeUnit::Px,
        U::Degrees => BridgeUnit::Degrees,
        U::Seconds => BridgeUnit::Seconds,
        U::Frames => BridgeUnit::Frames,
        U::PerSecond => BridgeUnit::PerSecond,
        U::Raw | U::Unset | U::PctDiag | U::FrameWidth | U::FrameHeight => BridgeUnit::Raw,
    }
}

#[frb(ignore)]
pub(crate) fn core_unit(unit: BridgeUnit) -> lumit_core::fx::params::Unit {
    use lumit_core::fx::params::Unit as U;
    match unit {
        BridgeUnit::Raw => U::Raw,
        BridgeUnit::Percent => U::Percent,
        BridgeUnit::Px => U::Px,
        BridgeUnit::Degrees => U::Degrees,
        BridgeUnit::Seconds => U::Seconds,
        BridgeUnit::Frames => U::Frames,
        BridgeUnit::PerSecond => U::PerSecond,
    }
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeParamPair {
    pub stem: String,
    pub x: String,
    pub y: String,
    pub is_point: bool,
}

#[frb(sync)]
pub fn list_pairs(effect: String) -> Vec<BridgeParamPair> {
    let Some(schema) =
        lumit_core::fx::builtins::def(&effect).map(lumit_core::fx::registry::EffectDef::schema)
    else {
        return Vec::new();
    };
    schema
        .pairs()
        .map(|p| BridgeParamPair {
            is_point: schema.drags_as_a_point(&p),
            stem: p.stem.to_owned(),
            x: p.x.to_owned(),
            y: p.y.to_owned(),
        })
        .collect()
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeParamGroup {
    pub label: String,
    pub params: Vec<String>,
    pub collapsed: bool,
    pub visible_when_param: Option<String>,
    pub visible_when_values: Vec<u32>,
}

/// The Lens flare's lens-pick parameter, whose value the per-element coating
/// rows' visibility is resolved against.
///
/// Spelled once, here, because getting it wrong is silent: the panel looks the
/// sibling up by id, finds nothing, and hides every row that names it — which
/// is exactly what shipping `"lens"` instead of `"lens_model"` did. The rows
/// that survived were the ones with an unreachable threshold, whose empty
/// value set means "always". The constants test pins this against the schema.
pub(crate) const LENS_PICK_PARAM: &str = "lens_model";

#[frb(sync)]
pub fn list_parameter_groups(effect: String) -> Vec<BridgeParamGroup> {
    parameters::list_parameter_groups(effect)
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeEnabledWhen {
    pub param: String,
    pub on: String,
    pub cond: BridgeEnabledCond,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub enum BridgeEnabledCond {
    BoolIs(bool),
    ChoiceIs(u32),
    ChoiceIsNot(u32),
    LayerSet,
    LayerUnset,
    Nought,
    NotNought,
    Or(String, Box<BridgeEnabledCond>),
}

#[frb(sync)]
pub fn list_enabled_when(effect: String) -> Vec<BridgeEnabledWhen> {
    parameters::list_enabled_when(effect)
}

#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BridgeRational {
    pub num: i64,
    pub den: i64,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BridgeBezierSide {
    pub speed: f64,
    pub influence: f64,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BridgeAutoSide {
    pub clamped: bool,
    pub speed: f64,
    pub influence: f64,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BridgeSideInterp {
    Hold,
    Linear,
    Bezier(BridgeBezierSide),
    Auto(BridgeAutoSide),
    Dynamic(dynamic_side::BridgeDynamicSide),
}

#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BridgeKeyframe {
    pub time: BridgeRational,
    pub value: f64,
    pub interp_in: BridgeSideInterp,
    pub interp_out: BridgeSideInterp,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeExpressionLanguage {
    Rhai,
    JavaScript,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub enum BridgeScalar {
    Layered(Box<BridgeScalar>, Vec<BridgeAnimationLane>),
    Static(f64),
    Keyframed(Vec<BridgeKeyframe>),
    Expression(
        String,
        BridgeExpressionLanguage,
        Option<Vec<BridgeKeyframe>>,
    ),
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub enum BridgeLaneBlend {
    Additive,
    Multiply,
    Override,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeAnimationLane {
    pub id: Uuid,
    pub name: String,
    pub enabled: bool,
    pub linked: bool,
    pub blend: BridgeLaneBlend,
    pub value: BridgeScalar,
    pub weight: BridgeScalar,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgePoint {
    pub x: BridgeScalar,
    pub y: BridgeScalar,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeColour {
    pub r: BridgeScalar,
    pub g: BridgeScalar,
    pub b: BridgeScalar,
    pub a: BridgeScalar,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeFileParam {
    pub paths: Vec<String>,
    pub index: BridgeScalar,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub enum BridgeEffectValue {
    Float(BridgeScalar),
    Point(BridgePoint),
    Colour(BridgeColour),
    Bool(bool),
    Choice(u32),
    Seed(BridgeScalar),
    File(BridgeFileParam),
    Layer(Option<Uuid>),
    Clip(Option<Uuid>),
    MaskPath(Option<Uuid>),
    Curve(Vec<Vec<f32>>),
    Shape(Vec<Vec<f32>>),
    Gradient {
        start: f64,
        end: f64,
        midpoints: Vec<f64>,
        stops: Vec<crate::api::shape::BridgeGradientStop>,
    },
    Text(String),
}

/// One effect in a layer's stack, as the Effect controls panel holds it.
///
/// A **detached copy**, not a live handle: reading the stack clones it out of the
/// document, and [`Self::set_value`] edits that clone without committing
/// anything. That is what makes a drag cheap — Dart stages a value, shows it
/// through a staged `LayerReference::set_effects`, and touches the
/// document, the undo history and the disk exactly once, on release, through
/// `LayerReference::set_effects` (docs/17 ABI v11/v12; GUIDE "Staging versus
/// committing").
#[frb(opaque)]
pub struct BridgeEffectInstance {
    pub(crate) effect: EffectInstance,
    offset: Rational,
    offered: Vec<String>,
    picture: bool,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BridgeParamSync {
    pub adds: Vec<String>,
    pub removes: Vec<BridgeUnusedParam>,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeUnusedParam {
    pub id: String,
    pub keyframed: bool,
    pub expression: bool,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeParamValue {
    pub id: String,
    pub value: BridgeEffectValue,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeEffectInstanceInfo {
    pub transform_crop: bool,
    pub id: Uuid,
    pub name: String,
    pub custom_name: Option<String>,
    pub part_of: Option<Uuid>,
    pub enabled: bool,
    pub audio: bool,
    pub values: Vec<BridgeParamValue>,
    pub linked_pairs: Vec<String>,
    pub badge_reason: Option<String>,
    pub badge_detail: Option<String>,
    pub derived_params: Vec<BridgeParamInfo>,
    pub hidden_rows: Vec<String>,
    pub disabled_rows: Vec<String>,
    pub hide_disabled_rows: bool,
    pub row_options: Vec<BridgeRowOptions>,
    pub row_labels: Vec<BridgeRowLabel>,
    pub node_graph_comp: Option<Uuid>,
}

/// Every value [`BridgeEffectInstanceInfo::badge_reason`] can take.
///
/// A closed list, spelled once, so the frontend's table of sentences can be
/// held against it — `test/l10n/engine_labels_test.dart` reads this very
/// declaration and fails if a reason has no translation, exactly as it does for
/// the import report's reasons and the colour config's refusals.
pub const BADGE_REASONS: &[&str] = &[
    "plugin_failed",
    "audio_plugin_failed",
    "plugin_disabled",
    "plugin_missing",
    "unknown_effect",
    "shader_failed",
    "addon_missing",
    "lfx_missing",
    "lfx_struck_off",
    "too_long",
    "classic_lost",
    "file_unusable",
];

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeShaderStatus {
    pub error: Option<String>,
    pub notes: Vec<String>,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeShaderTy {
    F32,
    Vec2,
    Vec3,
    Vec4,
    Picture,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeShaderPort {
    pub id: String,
    pub ty: BridgeShaderTy,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeShaderGraphNode {
    pub id: u32,
    pub kind: String,
    pub label: Option<String>,
    pub inputs: Vec<BridgeShaderPort>,
    pub outputs: Vec<BridgeShaderPort>,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeShaderGraphView {
    pub nodes: Vec<BridgeShaderGraphNode>,
    pub error: Option<BridgeShaderGraphError>,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeShaderNodeKind {
    pub kind: String,
    pub category: String,
}

#[frb(sync)]
pub fn list_shader_nodes() -> Vec<BridgeShaderNodeKind> {
    lumit_core::fx::shader::graph::NODE_SPECS
        .iter()
        .map(|spec| BridgeShaderNodeKind {
            kind: spec.kind.to_owned(),
            category: spec.category.to_owned(),
        })
        .collect()
}

#[frb(sync)]
pub fn shader_graph_view(graph: String) -> BridgeShaderGraphView {
    shader::shader_graph_view(graph)
}

#[frb(ignore)]
pub(crate) fn with_live_inputs<'a>(
    effect: &'a EffectInstance,
    doc: &lumit_core::model::Document,
) -> std::borrow::Cow<'a, EffectInstance> {
    let mut refreshed = std::borrow::Cow::Borrowed(effect);
    if lumit_core::fx::effects::node_graph::comp_of(effect).is_some() {
        lumit_core::fx::effects::node_graph::refresh(refreshed.to_mut(), doc);
    }
    refreshed
}

#[frb(ignore)]
pub(crate) fn read_instance_info(
    effect: &EffectInstance,
    offset: Rational,
    picture: bool,
) -> BridgeEffectInstanceInfo {
    read::instance(effect, offset, picture, true)
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeRowOptions {
    pub id: String,
    pub options: Vec<String>,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeRowLabel {
    pub id: String,
    pub label: String,
}

pub mod dynamic_side;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
