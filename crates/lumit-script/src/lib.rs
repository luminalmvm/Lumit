//! Commands: the named edits scripts, the command line and MCP make.
//!
//! # In plain terms
//!
//! A command is one name, some JSON arguments and a JSON answer:
//! `layer.add` with `{"comp": "Main", "kind": "camera"}` adds a camera and
//! answers with the layer it made. Each one becomes one op, or one
//! `Op::Batch`, committed through the project's [`DocumentStore`], so a
//! command is one undo step and every front end edits the document the same
//! way. They all go through [`dispatch`], and [`COMMANDS`] lists them with a
//! JSON Schema each, which is what MCP offers as its tools.
//!
//! What only the program around the document can do, saving, reading footage
//! files and exporting, goes through [`Host`].
//!
//! Commands run on the caller's thread and commit through the store, as a
//! shared project's threads do (docs/14 §1).

pub mod commands;
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
mod include;
#[cfg(not(target_arch = "wasm32"))]
pub mod live;
pub mod mcp;
mod reach;
pub mod reference;
#[cfg_attr(target_arch = "wasm32", allow(dead_code, unused_imports))]
pub mod script;

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use lumit_core::anim::SideInterp;
use lumit_core::model::{Composition, Document, EffectInstance, Layer, LayerKind, MediaRef};
use lumit_core::time::{CompTime, Duration, FrameRate};
use lumit_core::{ops::Op, store::DocumentStore};
use serde::Serialize;
use serde_json::Value;
use uuid::Uuid;

pub trait Host {
    fn store(&self) -> &DocumentStore;

    fn path(&self) -> Option<PathBuf>;

    fn stopped(&self) -> bool {
        false
    }

    fn press(&self, _action: Action) -> Result<(), ScriptError> {
        Err(ScriptError::Failed(
            "This host cannot run an effect action.".into(),
        ))
    }

    fn blender_scene(&self, _path: &Path) -> Result<String, ScriptError> {
        Err(ScriptError::Failed(
            "This host cannot open Blender scenes.".into(),
        ))
    }

    fn unsaved(&self) -> Option<bool> {
        None
    }

    fn new_key_side(&self) -> SideInterp {
        SideInterp::Linear
    }

    /// Save the project to `path`, or where it was last saved when that is
    /// `None`. Answers where it went.
    fn save(&self, path: Option<&Path>) -> Result<PathBuf, ScriptError>;

    fn pack(
        &self,
        _path: &Path,
        _collect: bool,
        _allowed: &dyn Fn(&Path) -> Result<(), ScriptError>,
    ) -> Result<Value, ScriptError> {
        Err(ScriptError::Failed(
            "This host cannot pack a project.".into(),
        ))
    }

    /// Bring `paths` in as footage items. Answers the new items' ids, in
    /// order.
    fn import_footage(&self, paths: &[PathBuf]) -> Result<Vec<Uuid>, ScriptError>;

    /// The layers placing footage item `item` in `comp` makes, topmost first,
    /// sized and timed from the file. Nothing is added: the command does that.
    fn footage_layers(&self, comp: &Composition, item: Uuid) -> Result<Vec<Layer>, ScriptError>;
    fn layer_has_audio(&self, doc: &lumit_core::model::Document, layer: &Layer) -> bool;

    /// Start exporting `comp` to `out`, or wherever the host puts an export
    /// when that is `None`. Answers a number to ask after it with.
    fn export_start(&self, comp: Uuid, out: Option<&Path>) -> Result<u64, ScriptError>;

    fn export_with(
        &self,
        comp: Uuid,
        out: Option<&Path>,
        settings: ExportOptions,
    ) -> Result<u64, ScriptError> {
        if settings != ExportOptions::default() {
            return Err(ScriptError::Failed(
                "This host cannot choose export settings.".into(),
            ));
        }
        self.export_start(comp, out)
    }

    fn save_export_preset(&self, _name: &str, _spec: Value) -> Result<(), ScriptError> {
        Err(ScriptError::Failed(
            "This host cannot save export presets.".into(),
        ))
    }

    fn export_status(&self, job: u64) -> Result<ExportStatus, ScriptError>;

    /// Stop export `job`. Stopping one that has finished does nothing.
    fn export_cancel(&self, job: u64) -> Result<(), ScriptError>;

    /// Start exporting `comp` to `out` from the project with `ops` made to
    /// it, as one row's version of a graphics template is. The project
    /// itself is left as it is. Exports wait their turn, so many can be
    /// started. Answers a number to ask after it with and the file it
    /// writes, which is never one already there. A host that does not say
    /// otherwise exports nothing.
    fn export_version(
        &self,
        comp: Uuid,
        ops: Vec<Op>,
        out: &Path,
    ) -> Result<(u64, PathBuf), ScriptError> {
        let _ = (comp, ops, out);
        Err(ScriptError::Failed("Rows cannot be exported here.".into()))
    }

    fn template_library(&self) -> Vec<LibraryTemplate> {
        Vec::new()
    }

    /// Bring the graphics template in the `.lumt` file at `path` into the
    /// project, as one step. Answers its comp, which is the one the project
    /// has when it already holds that version. A host that does not say
    /// otherwise brings nothing.
    fn template_bring(&self, path: &Path) -> Result<Uuid, ScriptError> {
        let _ = path;
        Err(ScriptError::Failed(
            "Graphics templates cannot be brought in here.".into(),
        ))
    }

    /// Save `comp` to the library as `name` in `group`, with the font files
    /// its text names when `pack_fonts` is on, and mark the comp as that
    /// save. Answers the file. A host that does not say otherwise saves
    /// nothing.
    fn template_save(
        &self,
        comp: Uuid,
        name: &str,
        group: &str,
        pack_fonts: bool,
    ) -> Result<PathBuf, ScriptError> {
        let _ = (comp, name, group, pack_fonts);
        Err(ScriptError::Failed(
            "Graphics templates cannot be saved here.".into(),
        ))
    }

    /// Bring the Lottie at `path` (a `.json` or a `.lottie`) in as comps, or an
    /// `.svg` or `.eps` as a comp of Shape layers, as one step: its precomps go in a
    /// folder named after the file, and its pictures are written beside it.
    /// Answers the main comp and what didn't come across, a line each.
    fn import_lottie(&self, path: &Path) -> Result<(Uuid, Vec<String>), ScriptError> {
        self.import_vector(path, lumit_lottie::import::svg::SvgLayers::Parts)
    }

    fn import_vector(
        &self,
        path: &Path,
        layers: lumit_lottie::import::svg::SvgLayers,
    ) -> Result<(Uuid, Vec<String>), ScriptError> {
        let bytes = lumit_ingress::read_capped(path, lumit_lottie::import::LIMITS.bytes)
            .map_err(|e| match e {
                lumit_ingress::IngressError::Io { .. } => format!("{e}."),
                e => lumit_lottie::LottieError::from(e).to_string(),
            })
            .map_err(ScriptError::Failed)?;
        let named = |ext: &str| {
            path.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case(ext))
        };
        let imported = if named("svg") || named("svgz") {
            lumit_lottie::import::svg::import_as(&bytes, path, layers)
        } else if named("eps") {
            lumit_lottie::import::eps::import_as(&bytes, path, layers, &mut |_| true)
        } else {
            lumit_lottie::import::import(&bytes, path)
        }
        .map_err(|e| ScriptError::Failed(e.to_string()))?;
        for (file, data) in &imported.files {
            if lumit_ingress::files::read(file).is_ok_and(|old| old == *data) {
                continue;
            }
            let written = file
                .parent()
                .map_or(Ok(()), lumit_ingress::files::create_dir_all)
                .and_then(|()| lumit_ingress::files::write(file, data));
            written.map_err(|e| {
                ScriptError::Failed(format!("{} could not be written: {e}.", file.display()))
            })?;
        }
        let base = self.store().snapshot().items.len();
        let ops = imported
            .items
            .into_iter()
            .enumerate()
            .map(|(n, item)| Op::AddItem {
                index: base + n,
                item: Box::new(item),
            })
            .collect();
        self.store()
            .commit(Op::Batch { ops })
            .map_err(|e| ScriptError::Failed(e.to_string()))?;
        let lines = imported
            .report
            .iter()
            .map(|row| format!("{}: {}", row.path, row.reason))
            .collect();
        Ok((imported.main, lines))
    }

    /// Write `comp` to `out` as a Lottie, a dotLottie or an animated SVG.
    /// Answers what won't come across, a line each. A host that does not say
    /// otherwise writes nothing.
    fn export_vector(
        &self,
        comp: Uuid,
        out: &Path,
        settings: &lumit_lottie::settings::Settings,
    ) -> Result<Vec<String>, ScriptError> {
        let _ = (comp, out, settings);
        Err(ScriptError::Failed(
            "Lottie and SVG files cannot be written here.".into(),
        ))
    }

    /// Render frame `frame` of `comp` at `scale` of its size to a new PNG at
    /// `out`, never over a file. Answers the picture's width and height. A
    /// host that does not say otherwise renders nothing.
    fn render_frame(
        &self,
        comp: Uuid,
        frame: u64,
        scale: f32,
        out: &Path,
    ) -> Result<(u32, u32), ScriptError> {
        let _ = (comp, frame, scale, out);
        Err(ScriptError::Failed(
            "Frames cannot be rendered here.".into(),
        ))
    }

    fn may_write_over(&self, _comp: Uuid, _out: &Path) -> Result<(), ScriptError> {
        Ok(())
    }

    fn export_frame(
        &self,
        _comp: Uuid,
        _frame: u64,
        _out: &Path,
        _settings: FrameOptions,
    ) -> Result<(u32, u32), ScriptError> {
        Err(ScriptError::Failed(
            "This host cannot export a frame with those settings.".into(),
        ))
    }

    /// Show `comp` in the Viewer, and answer whether it is shown. Where there
    /// is no Viewer, as on the command line, this does nothing.
    fn open_comp(&self, comp: Uuid) -> Result<bool, ScriptError> {
        let _ = comp;
        Ok(false)
    }

    /// The comp open in the Viewer, which After Effects calls the active
    /// item. Where there is no Viewer there is none.
    fn active_comp(&self) -> Option<Uuid> {
        None
    }

    /// The ops that make `parent` the parent of `layer` in `comp`, or leave it
    /// with none. By default only the parent changes, so the layer jumps with
    /// it; a host that can place layers also changes the layer's transform so
    /// it stays where it is at comp time `at`, as After Effects does.
    fn parent_ops(&self, comp: Uuid, layer: Uuid, parent: Option<Uuid>, at: CompTime) -> Vec<Op> {
        let _ = at;
        vec![Op::SetLayerParent {
            comp,
            layer,
            parent,
        }]
    }

    /// What stops a script run through MCP at its next step, when the host
    /// has a Stop for it. By default nothing does.
    fn stop_flag(&self) -> Arc<AtomicBool> {
        Arc::default()
    }

    /// How long the source of `layer` in comp `comp` runs, when the host can
    /// read it: a footage file's length. By default it is not known.
    fn source_length(&self, comp: Uuid, layer: &Layer) -> Option<Duration> {
        let _ = (comp, layer);
        None
    }

    fn follow_copies(&self, doc: &Document, comp: &Composition, ops: &mut [Op]) {
        let _ = (doc, comp, ops);
    }

    fn source_size(&self, comp: Uuid, layer: &Layer) -> Option<(u32, u32)> {
        let _ = (comp, layer);
        None
    }

    fn footage_info(&self, item: Uuid) -> Option<FootageInfo> {
        let _ = item;
        None
    }

    fn model_file(&self, item: Uuid) -> Result<ModelFile, ScriptError> {
        let _ = item;
        Err(ScriptError::Failed("Models cannot be read here.".into()))
    }

    fn model_rows(&self, doc: &Document, layer: &Layer) -> Result<ModelRows, ScriptError> {
        let _ = (doc, layer);
        Err(ScriptError::Failed("Models cannot be read here.".into()))
    }

    fn model_kind(
        &self,
        doc: &Document,
        layer: &Layer,
        rows: ModelRows,
    ) -> Result<LayerKind, ScriptError> {
        let _ = (doc, layer, rows);
        Err(ScriptError::Failed("Models cannot be read here.".into()))
    }

    fn first_lights(&self, comp: &Composition) -> Vec<Layer> {
        let _ = comp;
        Vec::new()
    }

    fn colour_config(&self, path: &Path) -> Result<MediaRef, ScriptError> {
        let _ = path;
        Err(ScriptError::Failed(
            "A colour configuration cannot be set here.".into(),
        ))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModelFile {
    pub materials: Vec<String>,
    pub parts: Vec<ModelPart>,
    pub takes: Vec<String>,
    pub cameras: usize,
    pub lights: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModelPart {
    pub name: String,
    pub path: String,
    pub depth: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModelRows {
    pub materials: Vec<EffectInstance>,
    pub parts: Vec<EffectInstance>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FootageInfo {
    /// The picture's size, nought for sound alone.
    pub width: u32,
    pub height: u32,
    /// The rate it plays at. `None` for a still or for sound alone.
    pub frame_rate: Option<FrameRate>,
    /// How long it runs. `None` for a still.
    pub duration: Option<Duration>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LibraryTemplate {
    pub name: String,
    /// The folder it is in under the templates folder, parted by `/`. Empty
    /// at the top.
    pub group: String,
    pub path: PathBuf,
    /// The same through every version of one template.
    pub id: Uuid,
    pub version: u32,
    pub width: u32,
    pub height: u32,
    pub seconds: f64,
    pub controls: Vec<String>,
    /// The fonts it names that are neither on this machine nor in the file.
    pub missing_fonts: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportState {
    Running,
    Done,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExportStatus {
    pub state: ExportState,
    pub done: u64,
    pub total: u64,
    pub path: PathBuf,
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ScriptError {
    #[error("There is no command called {0}.")]
    UnknownCommand(String),
    #[error("{0}")]
    BadArgs(String),
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Failed(String),
    #[error("Stopped.")]
    Stopped,
}

impl ScriptError {
    /// The error's stable name: `unknown-command`, `bad-args`, `not-found`,
    /// `failed` or `stopped`.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            ScriptError::UnknownCommand(_) => "unknown-command",
            ScriptError::BadArgs(_) => "bad-args",
            ScriptError::NotFound(_) => "not-found",
            ScriptError::Failed(_) => "failed",
            ScriptError::Stopped => "stopped",
        }
    }
}

impl From<lumit_core::ops::OpError> for ScriptError {
    /// The op's reason as a sentence: "the layer is locked" reads as
    /// "The layer is locked."
    fn from(e: lumit_core::ops::OpError) -> Self {
        sentence(e)
    }
}

fn sentence(e: impl std::fmt::Display) -> ScriptError {
    let reason = e.to_string();
    let mut letters = reason.chars();
    let first = letters.next().map(|c| c.to_uppercase().collect::<String>());
    ScriptError::Failed(format!(
        "{}{}.",
        first.unwrap_or_default(),
        letters.as_str()
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Command {
    pub name: &'static str,
    pub summary: &'static str,
    pub schema: &'static str,
}

#[derive(Default, PartialEq)]
pub struct ExportOptions {
    pub preset: Option<String>,
    pub spec: Option<Value>,
    pub range: Option<[usize; 2]>,
}

#[derive(Clone, Copy, Default, PartialEq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FrameFormat {
    #[default]
    Png,
    Png16,
    Exr,
}

pub struct FrameOptions {
    pub format: FrameFormat,
    pub scale: f32,
    pub colour_space: Option<String>,
    pub overwrite: bool,
}

pub struct Action {
    pub comp: Uuid,
    pub layer: Uuid,
    pub effect: Uuid,
    pub param: String,
    pub frame: u64,
}

/// Run command `name` with `args` (an object, or null for none) and answer
/// what it did. Its paths go wherever they say, as the caller is the person.
pub fn dispatch(host: &dyn Host, name: &str, args: Value) -> Result<Value, ScriptError> {
    commands::run(host, None, name, args)
}

pub fn pack(host: &dyn Host, path: &Path, collect: bool) -> Result<Value, ScriptError> {
    commands::project::pack_to(host, None, reach::permitted(path)?, collect)
}

pub fn dispatch_without_files(
    host: &dyn Host,
    name: &str,
    args: Value,
) -> Result<Value, ScriptError> {
    commands::run(host, Some(&reach::Reach::default()), name, args)
}

/// Run `run` as one undo step: whatever it commits is undone together, and
/// taken back straight away when it fails or is stopped, so a run that went
/// wrong leaves nothing half done and nothing to redo.
///
/// Refused while another undo group is open, so the run owns its group. Any
/// local commit made during the run joins the group, so the app keeps the
/// interface from editing while a run is going.
pub fn one_step<T>(
    store: &DocumentStore,
    run: impl FnOnce() -> Result<T, ScriptError>,
) -> Result<T, ScriptError> {
    if !store.begin_own_undo_group() {
        return Err(ScriptError::Failed(
            "Another change is still being made. Try again when it has finished.".into(),
        ));
    }
    let out = run();
    if out.is_ok() {
        store.end_undo_group();
    } else {
        // If an edit will not come off, the store keeps the run as one undo
        // step instead, and why the run stopped is still the thing to hear.
        let _ = store.abandon_undo_group();
    }
    out
}
