//! Reading an Illustrator document one layer at a time.
//!
//! # In plain terms
//!
//! An `.ai` file saved the usual way holds the artwork twice: once in
//! Illustrator's own form, and once as a PDF, which is the copy every other
//! program reads. ffmpeg opens neither. This module reads the PDF. [`open`]
//! lists each artboard, a page of the PDF, with its top-level layers, their
//! names and whether they are switched on. [`read_layer`] draws one of them
//! as an ordinary RGBA frame the size of its artboard, so a layer sits where
//! it sat in Illustrator with no transform at all.
//!
//! Illustrator writes each top-level layer as a part of the page that a PDF
//! reader can switch off. A layer is drawn on its own by switching the others
//! off and drawing the page. That is done to a copy of the file's bytes in
//! memory, with a new list of switches added on the end the way a PDF editor
//! saves a change.
//!
//! The artwork is vectors, and the frame is pixels: a point in Illustrator is
//! a pixel here, which is the size After Effects gives the same file.
//!
//! Not read, with an error that says so: a file with no PDF copy, which is one
//! from before Illustrator 9. A file saved with Create PDF Compatible File
//! switched off opens as the one page of text Illustrator leaves in its place.
//!
//! The PDF itself is parsed and drawn by `hayro`. It is a stranger's bytes
//! going through somebody else's code, and a file can ask for more memory
//! than its stated size lets on. So the reading is done in a helper program,
//! `lumit-media-broker`, with a cap on its memory and a limit on its time:
//! see `helper`. A file that breaks the reader ends the helper, and the
//! read comes back as an error.

use std::path::Path;

use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::content::ops::TypedInstruction;
use hayro::hayro_syntax::object::{Array, Dict, Name, Object, ObjectIdentifier, Stream};
use hayro::hayro_syntax::page::Page;
use hayro::hayro_syntax::Pdf;
use hayro::kurbo::Affine;
use hayro::vello_cpu::color::palette::css::TRANSPARENT;
use hayro::vello_cpu::peniko::ImageAlphaType;
use hayro::vello_cpu::{Pixmap, RasterizerSettings, RenderContext, Resources, TargetInit};
use hayro::{RenderCache, RenderSettings};
use lumit_ingress::{checked_raster_bytes, Budget, Limits};

use crate::decode::{DecodedFrame, PixelFormat};
use crate::probe::{MediaProbe, VideoInfo};
use crate::MediaError;

pub mod helper;
pub mod paths;
mod private;
mod runs;
mod sublayers;

const LIMITS: Limits = Limits::IMAGE;

/// The longest file that is read. All of it is held in memory while a layer
/// is drawn, and a document heavy with placed pictures runs to hundreds of
/// megabytes.
const MAX_FILE: u64 = 1 << 30;

/// The longest side that is drawn, in pixels. It is the largest composition
/// there is, and a little over Illustrator's own canvas.
const MAX_SIDE: u32 = 16_384;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AiLayer {
    pub name: String,
    pub visible: bool,
    /// The object in the PDF that switches this layer on and off.
    switch: (i32, i32),
    /// The blend mode of each run of the layer's objects, bottom first, as
    /// the PDF names it: `Normal`, `Screen`, `Multiply` and so on. Two or
    /// more runs are drawn one at a time by [`read_layer`]. Empty for a layer
    /// that paints nothing, or whose drawing couldn't be read.
    #[serde(default)]
    pub blends: Vec<String>,
    /// The layers inside this one, each listed after the one it is in, when
    /// the document was opened with [`open_sublayers`] and the layer could be
    /// cut along them. Empty otherwise.
    #[serde(default)]
    pub sublayers: Vec<AiSublayer>,
    /// The layer cut along its sublayers, bottom first: stretches of objects
    /// of one sublayer in one blend mode. A piece is drawn by [`read_layer`]
    /// given [`piece`] of its place here as the run. Empty when
    /// [`Self::sublayers`] is.
    #[serde(default)]
    pub pieces: Vec<AiPiece>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AiSublayer {
    pub name: String,
    /// Whether it is switched on in Illustrator.
    pub visible: bool,
    /// The sublayer or group it is in, counted through
    /// [`AiLayer::sublayers`]. `None` for one directly in the top-level
    /// layer.
    pub parent: Option<u32>,
    #[serde(default)]
    pub kind: AiKind,
}

/// What an [`AiSublayer`] is: a layer, or a group of objects, which has no
/// name of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum AiKind {
    #[default]
    Layer,
    Group,
    ClipGroup,
    /// A Live Paint group, holding the faces and edges it paints.
    LivePaint,
}

/// The run number [`read_paths`] takes for every path of a layer, each told
/// the sublayer or group it is in and its blend mode.
pub const OBJECTS: u32 = 1 << 30;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AiPiece {
    /// The sublayer it is from, counted through [`AiLayer::sublayers`].
    /// `None` for objects directly in the top-level layer, or a group drawn
    /// whole that takes in several sublayers.
    pub sublayer: Option<u32>,
    /// As [`AiLayer::blends`] names it.
    pub blend: String,
    /// Where it paints: left, top, width and height in the document's
    /// pixels, the frame [`read_layer`] draws it on. `None` when that could
    /// not be worked out.
    #[serde(default)]
    pub bounds: Option<[u32; 4]>,
}

/// Marks a run number as a piece of a layer cut along its sublayers.
const PIECE: u32 = 1 << 31;

/// Marks a piece as one of a layer cut along its sublayers only, its groups
/// left whole: see [`open_sublayers`].
const SHALLOW: u32 = 1 << 29;

/// The run number [`read_layer`] and [`read_paths`] take for a layer's piece
/// `index`, counted through [`AiLayer::pieces`] of a document opened with
/// [`open_sublayers`] and `groups` set.
#[must_use]
pub fn piece(index: u32) -> u32 {
    PIECE | (index & !(PIECE | SHALLOW))
}

/// [`piece`], of a document opened with [`open_sublayers`] and `groups` not
/// set.
#[must_use]
pub fn sublayer_piece(index: u32) -> u32 {
    piece(index) | SHALLOW
}

/// Which piece run number `run` names, counted through [`AiLayer::pieces`].
fn piece_index(run: u32) -> u32 {
    run & !(PIECE | SHALLOW)
}

/// Whether the piece `run` names is one of a layer cut down to its groups.
fn opens_groups(run: u32) -> bool {
    run & SHALLOW == 0
}

/// Whether run number `run` names a piece of a layer, as [`piece`] makes it.
#[must_use]
pub fn is_piece(run: u32) -> bool {
    run & PIECE != 0
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AiArtboard {
    pub width: u32,
    pub height: u32,
    /// Bottom first. A layer's place in this list is the index [`read_layer`]
    /// takes. Empty for a file whose layers can't be told apart, which is
    /// still a picture: [`read_layer`] draws all of it.
    pub layers: Vec<AiLayer>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AiDocument {
    pub artboards: Vec<AiArtboard>,
}

impl AiDocument {
    #[must_use]
    pub fn artboard(&self, at: u32) -> Option<&AiArtboard> {
        self.artboards.get(usize::try_from(at).ok()?)
    }
}

fn bad(what: &'static str) -> MediaError {
    MediaError::Ai(what)
}

const UNREADABLE: &str = "the file could not be read";

/// Every reason the reader gives. The helper's comes back as text, and this
/// is how the caller tells which one it was. One left out of here comes back
/// as [`UNREADABLE`].
const REASONS: [&str; 7] = [
    UNREADABLE,
    "the file has no PDF copy of the artwork to read",
    "the file is damaged, or locked with a password",
    "no artboard",
    "the artboard size is out of range",
    "the layers can't be told apart",
    "no such layer",
];

#[must_use]
pub fn is_ai(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("ai"))
}

pub fn open(path: &Path) -> Result<AiDocument, MediaError> {
    helper::open(path)
}

/// [`open`], in this process. Only the helper does this to a file it is given.
fn open_here(path: &Path) -> Result<AiDocument, MediaError> {
    let bytes = lumit_ingress::read_capped(path, MAX_FILE)?;
    guarded(move || Ok(parse(bytes)?.1))
}

/// [`open`], with each layer cut along its sublayers where that can be done
/// with certainty: see [`AiLayer::pieces`]. Slower, as Illustrator's own copy
/// of the document is read as well.
pub fn open_sublayers(path: &Path, groups: bool) -> Result<AiDocument, MediaError> {
    let doc = helper::open_sublayers(path, groups)?;
    boxes::remember(path, groups, &doc);
    Ok(doc)
}

/// The boxes of the pieces of the documents read last, so a footage item of
/// each is measured without reading the document again: one reading of the
/// whole document gives them all.
mod boxes {
    use std::path::{Path, PathBuf};
    use std::sync::{Mutex, OnceLock};
    use std::time::SystemTime;

    use super::AiDocument;

    /// How many documents are remembered. Each takes a few bytes a piece.
    const DOCUMENTS: usize = 8;

    type Stamp = (PathBuf, u64, Option<SystemTime>);
    type Boxes = Vec<Vec<Vec<Option<[u32; 4]>>>>;
    /// A document as it was read, and whether it was cut down to its groups.
    type Key = (Stamp, bool);

    fn held() -> &'static Mutex<Vec<(Key, Boxes)>> {
        static HELD: OnceLock<Mutex<Vec<(Key, Boxes)>>> = OnceLock::new();
        HELD.get_or_init(|| Mutex::new(Vec::new()))
    }

    fn stamp(path: &Path) -> Option<Stamp> {
        let len = lumit_ingress::files::len(path).ok()?;
        let at = lumit_ingress::files::modified(path).ok();
        Some((path.to_path_buf(), len, at))
    }

    /// Keep the boxes `doc`, read from `path` and cut down to its groups when
    /// `groups` is set, gives its pieces.
    pub(super) fn remember(path: &Path, groups: bool, doc: &AiDocument) {
        let (Some(stamp), Ok(mut held)) = (stamp(path), held().lock()) else {
            return;
        };
        let boxes = doc
            .artboards
            .iter()
            .map(|board| {
                let layers = board.layers.iter();
                layers
                    .map(|layer| layer.pieces.iter().map(|p| p.bounds).collect())
                    .collect()
            })
            .collect();
        held.retain(|((s, cut), _)| s.0 != stamp.0 || *cut != groups);
        held.push(((stamp, groups), boxes));
        if held.len() > DOCUMENTS {
            held.remove(0);
        }
    }

    /// The box of the piece run number `run` names, of layer `index` of
    /// `path`, reading the whole document once when it isn't remembered. One
    /// reading at a time, so the footage items of one document waiting on it
    /// don't each read it.
    pub(super) fn of(path: &Path, artboard: u32, index: u32, run: u32) -> Option<[u32; 4]> {
        let key = (stamp(path)?, super::opens_groups(run));
        let piece = super::piece_index(run);
        let look = |held: &[(Key, Boxes)]| {
            let (_, boxes) = held.iter().find(|(k, _)| *k == key)?;
            *boxes
                .get(usize::try_from(artboard).ok()?)?
                .get(usize::try_from(index).ok()?)?
                .get(usize::try_from(piece).ok()?)?
        };
        static READING: Mutex<()> = Mutex::new(());
        if let Some(found) = look(&held().lock().ok()?) {
            return Some(found);
        }
        let _one = READING.lock().ok()?;
        if let Some(found) = look(&held().lock().ok()?) {
            return Some(found);
        }
        super::open_sublayers(path, key.1).ok()?;
        look(&held().lock().ok()?)
    }
}

/// [`open_sublayers`], in this process. Only the helper does this to a file it
/// is given.
fn open_sublayers_here(path: &Path, groups: bool) -> Result<AiDocument, MediaError> {
    let bytes = lumit_ingress::read_capped(path, MAX_FILE)?;
    guarded(move || {
        let (pdf, mut doc) = parse(bytes)?;
        describe_sublayers(&pdf, &mut doc, groups);
        Ok(doc)
    })
}

/// The document's size, or for `layer` a piece of one of its layers, the size
/// of the frame [`read_layer`] draws that piece on.
pub fn probe(
    path: &Path,
    artboard: u32,
    layer: Option<(u32, Option<u32>)>,
) -> Result<MediaProbe, MediaError> {
    let (width, height) = match layer {
        Some((index, Some(run))) if run & PIECE != 0 => {
            let [_, _, width, height] = piece_box(path, artboard, index, run)?;
            (width, height)
        }
        _ => {
            let doc = open(path)?;
            let doc = doc.artboard(artboard).ok_or_else(|| bad("no artboard"))?;
            (doc.width, doc.height)
        }
    };
    Ok(MediaProbe {
        duration_seconds: 0.0,
        container: "ai".into(),
        video: Some(VideoInfo {
            width,
            height,
            // What ffmpeg says of any other still.
            fps_num: 25,
            fps_den: 1,
            codec: "ai".into(),
        }),
        audio: None,
        more_audio: Vec::new(),
        timecode: None,
    })
}

/// Where piece `run` of layer `index` paints, as [`AiPiece::bounds`] gives
/// it: the frame [`read_layer`] draws it on.
pub fn piece_box(
    path: &Path,
    artboard: u32,
    index: u32,
    run: u32,
) -> Result<[u32; 4], MediaError> {
    match boxes::of(path, artboard, index, run) {
        Some(found) => Ok(found),
        None => helper::piece_box(path, artboard, index, run),
    }
}

/// [`piece_box`], in this process. Only the helper does this to a file it is
/// given.
fn piece_box_here(
    path: &Path,
    artboard: u32,
    index: u32,
    run: u32,
) -> Result<[u32; 4], MediaError> {
    let bytes = lumit_ingress::read_capped(path, MAX_FILE)?;
    guarded(move || {
        let (pdf, doc) = picked(bytes, artboard, Some(index), Some(run))?;
        piece_box_of(&pdf, artboard, &doc)
    })
}

/// One layer drawn on a transparent frame the size of the artboard, or every
/// layer that is switched on when `index` is `None`. A piece of a layer is
/// drawn on a frame only as big as [`piece_box`] says.
///
/// `index` counts through [`AiDocument::layers`]. The layer is drawn whether
/// or not it is switched on in the file. `target_width` draws the frame that
/// much narrower, keeping its shape. It never draws it wider. `run` draws
/// only that run of the layer's objects, counted through
/// [`AiLayer::blends`], and is passed over for a layer of one run.
pub fn read_layer(
    path: &Path,
    artboard: u32,
    index: Option<u32>,
    run: Option<u32>,
    target_width: Option<u32>,
) -> Result<DecodedFrame, MediaError> {
    let bounds = known_box(path, artboard, index, run);
    let deadline = helper::DEADLINE;
    helper::read_layer(path, artboard, index, run, target_width, bounds, deadline)
}

#[cfg(any(test, feature = "test-fixtures"))]
pub fn read_layer_within(
    path: &Path,
    artboard: u32,
    index: Option<u32>,
    run: Option<u32>,
    target_width: Option<u32>,
    deadline: std::time::Duration,
) -> Result<DecodedFrame, MediaError> {
    let bounds = known_box(path, artboard, index, run);
    helper::read_layer(path, artboard, index, run, target_width, bounds, deadline)
}

/// The box of the piece `run` of layer `index` asks for, when this process
/// has it from the reading that listed the pieces. The helper then draws the
/// piece there and need not find it again.
fn known_box(
    path: &Path,
    artboard: u32,
    index: Option<u32>,
    run: Option<u32>,
) -> Option<[u32; 4]> {
    let (index, run) = (index?, run.filter(|run| is_piece(*run))?);
    boxes::of(path, artboard, index, run)
}

/// [`read_layer`], in this process. Only the helper does this to a file it is
/// given.
fn read_layer_here(
    path: &Path,
    artboard: u32,
    index: Option<u32>,
    run: Option<u32>,
    target_width: Option<u32>,
) -> Result<DecodedFrame, MediaError> {
    let bytes = lumit_ingress::read_capped(path, MAX_FILE)?;
    guarded(move || draw(bytes, artboard, index, run, target_width))
}

/// The document a helper that answers one read after another keeps between
/// them: the file read and parsed once, and cut along its sublayers the first
/// time a piece of it is asked for. A layer cut into hundreds of pieces is
/// then read once rather than once a piece.
pub(super) struct Held {
    /// The file it was read from, with its length and when it was written,
    /// so that a file written again since is read again.
    file: (std::path::PathBuf, u64, Option<std::time::SystemTime>),
    pdf: Pdf,
    doc: AiDocument,
    /// For each artboard, cut down to its groups, and along its sublayers only.
    cuts: Vec<[Option<Option<Cuts>>; 2]>,
}

/// The document at `path`: the one in `held` when that is it and the file is
/// unchanged, else read afresh in its place. The one held before is let go
/// before the next is read, so never more than one is held.
fn hold<'a>(held: &'a mut Option<Held>, path: &Path) -> Result<&'a mut Held, MediaError> {
    let meta = std::fs::metadata(path)?;
    let file = (path.to_path_buf(), meta.len(), meta.modified().ok());
    if held.as_ref().is_some_and(|held| held.file == file) {
        return held.as_mut().ok_or_else(|| bad(UNREADABLE));
    }
    *held = None;
    let bytes = lumit_ingress::read_capped(path, MAX_FILE)?;
    let (pdf, doc) = guarded(move || parse(bytes))?;
    let cuts = doc.artboards.iter().map(|_| [None, None]).collect();
    Ok(held.insert(Held {
        file,
        pdf,
        doc,
        cuts,
    }))
}

type Board<'a> = (&'a Pdf, &'a AiArtboard, &'a mut [Option<Option<Cuts>>; 2]);

fn board(held: &mut Held, artboard: u32) -> Result<Board<'_>, MediaError> {
    let at = usize::try_from(artboard).map_err(|_| bad("no artboard"))?;
    match (held.doc.artboards.get(at), held.cuts.get_mut(at)) {
        (Some(doc), Some(cuts)) => Ok((&held.pdf, doc, cuts)),
        _ => Err(bad("no artboard")),
    }
}

/// [`read_layer_here`], of the document kept in `held`.
pub(super) fn read_layer_held(
    held: &mut Option<Held>,
    path: &Path,
    (artboard, index, run): (u32, Option<u32>, Option<u32>),
    target_width: Option<u32>,
    bounds: Option<[u32; 4]>,
) -> Result<DecodedFrame, MediaError> {
    let (pdf, doc, cuts) = board(hold(held, path)?, artboard)?;
    guarded(|| {
        let picked = pick(pdf, artboard, doc, cuts, index, run)?;
        let pdf = picked.as_ref().unwrap_or(pdf);
        drawn(pdf, artboard, doc, run, target_width, bounds)
    })
}

/// [`piece_box_here`], of the document kept in `held`.
pub(super) fn piece_box_held(
    held: &mut Option<Held>,
    path: &Path,
    (artboard, index, run): (u32, u32, u32),
) -> Result<[u32; 4], MediaError> {
    let (pdf, doc, cuts) = board(hold(held, path)?, artboard)?;
    guarded(|| {
        let picked = pick(pdf, artboard, doc, cuts, Some(index), Some(run))?;
        piece_box_of(picked.as_ref().unwrap_or(pdf), artboard, doc)
    })
}

/// The paths of one layer, or of one run or piece of it when `run` is given, as
/// [`read_layer`] takes it.
pub fn read_paths(
    path: &Path,
    artboard: u32,
    index: Option<u32>,
    run: Option<u32>,
) -> Result<Vec<paths::AiPath>, MediaError> {
    helper::read_paths(path, artboard, index, run)
}

/// [`read_paths`], in this process. Only the helper does this to a file it
/// is given.
fn read_paths_here(
    path: &Path,
    artboard: u32,
    index: Option<u32>,
    run: Option<u32>,
) -> Result<Vec<paths::AiPath>, MediaError> {
    let bytes = lumit_ingress::read_capped(path, MAX_FILE)?;
    guarded(move || paths::paths(bytes, artboard, index, run))
}

/// Run `read`, turning a panic inside the PDF reader into an error. The
/// workspace's own code can't panic, and this is the one place that calls into
/// a parser that may.
fn guarded<T>(read: impl FnOnce() -> Result<T, MediaError>) -> Result<T, MediaError> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(read))
        .unwrap_or_else(|_| Err(bad(UNREADABLE)))
}

fn load(bytes: Vec<u8>) -> Result<Pdf, MediaError> {
    if !bytes.starts_with(b"%PDF-") {
        return Err(bad("the file has no PDF copy of the artwork to read"));
    }
    Pdf::new(bytes).map_err(|_| bad("the file is damaged, or locked with a password"))
}

fn parse(bytes: Vec<u8>) -> Result<(Pdf, AiDocument), MediaError> {
    let pdf = load(bytes)?;
    let mut budget = Budget::new(LIMITS);
    let mut artboards = Vec::new();
    for page in pdf.pages().iter() {
        budget.take_items(1)?;
        artboards.push(describe(&pdf, page)?);
    }
    if artboards.is_empty() {
        return Err(bad("no artboard"));
    }
    Ok((pdf, AiDocument { artboards }))
}

fn page(pdf: &Pdf, artboard: u32) -> Result<&Page<'_>, MediaError> {
    let at = usize::try_from(artboard).ok();
    at.and_then(|at| pdf.pages().get(at))
        .ok_or_else(|| bad("no artboard"))
}

fn frame_size(page: &Page<'_>) -> Result<(u32, u32), MediaError> {
    let (width, height) = page.render_dimensions();
    let side = |points: f32| {
        let pixels = points.round();
        (1.0..=MAX_SIDE as f32)
            .contains(&pixels)
            .then_some(pixels as u32)
    };
    side(width)
        .zip(side(height))
        .ok_or_else(|| bad("the artboard size is out of range"))
}

fn describe(pdf: &Pdf, page: &Page<'_>) -> Result<AiArtboard, MediaError> {
    let (width, height) = frame_size(page)?;
    let mut doc = AiArtboard {
        width,
        height,
        layers: Vec::new(),
    };
    // With nowhere to add the new switches, the file is one picture.
    if startxref(pdf.data().as_ref()).is_none() {
        return Ok(doc);
    }
    let catalog: Dict<'_> = pdf.xref().get(pdf.xref().root_id()).unwrap_or_default();
    let config = catalog
        .get::<Dict<'_>>("OCProperties")
        .and_then(|all| all.get::<Dict<'_>>("D"))
        .unwrap_or_default();
    let listed = |key: &str, switch: (i32, i32)| {
        config.get::<Array<'_>>(key).is_some_and(|list| {
            let mut refs = list.raw_iter().filter_map(|item| item.as_obj_ref());
            refs.any(|r| (r.obj_number, r.gen_number) == switch)
        })
    };
    let off_unless_listed = config
        .get::<Name<'_>>("BaseState")
        .is_some_and(|state| state.as_str() == "OFF");

    let mut budget = Budget::new(LIMITS);
    let properties = &page.resources().properties;
    let mut depth = 0usize;
    let mut operations = page.typed_operations();
    while let Some(operation) = operations.next() {
        match operation {
            TypedInstruction::BeginMarkedContentWithProperties(marked) => {
                depth += 1;
                let Object::Name(key) = marked.1 else {
                    continue;
                };
                let (Some(switch), Some(dict)) = (
                    properties.get_ref(key.as_ref()),
                    properties.get::<Dict<'_>>(key.as_ref()),
                ) else {
                    continue;
                };
                let switch = (switch.obj_number, switch.gen_number);
                let is_group = dict
                    .get::<Name<'_>>("Type")
                    .is_some_and(|kind| kind.as_str() == "OCG");
                if depth != 1 || !is_group || doc.layers.iter().any(|l| l.switch == switch) {
                    continue;
                }
                budget.take_items(1)?;
                let name = dict
                    .get::<hayro::hayro_syntax::object::String<'_>>("Name")
                    .map(|name| text(name.as_bytes()))
                    .unwrap_or_default();
                let visible = if off_unless_listed {
                    listed("ON", switch)
                } else {
                    !listed("OFF", switch)
                };
                doc.layers.push(AiLayer {
                    name,
                    visible,
                    switch,
                    blends: Vec::new(),
                    sublayers: Vec::new(),
                    pieces: Vec::new(),
                });
            }
            TypedInstruction::BeginMarkedContent(_) => depth += 1,
            TypedInstruction::EndMarkedContent(_) => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    // Each layer's runs of one blend mode.
    if let Some(data) = page.page_stream() {
        if let Some(ops) = runs::ops(data) {
            let runs: Vec<Vec<String>> = doc
                .layers
                .iter()
                .map(|layer| {
                    let paints = layer_paints(page, data, &ops, layer.switch);
                    let refs: Vec<&runs::Paint> = paints.iter().collect();
                    runs::runs(&refs).0
                })
                .collect();
            for (layer, blends) in doc.layers.iter_mut().zip(runs) {
                layer.blends = blends;
            }
        }
    }
    Ok(doc)
}

/// A PDF text string: UTF-16 or UTF-8 behind its mark, or else one byte a
/// character.
fn text(bytes: &[u8]) -> String {
    match bytes {
        [0xfe, 0xff, rest @ ..] => {
            let units: Vec<u16> = rest
                .chunks_exact(2)
                .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
                .collect();
            String::from_utf16_lossy(&units)
        }
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => bytes.iter().map(|b| char::from(*b)).collect(),
    }
}

const TAIL: usize = 1 << 16;

/// Where the file's newest table of objects starts, which a change added on
/// the end has to point back to.
fn startxref(data: &[u8]) -> Option<usize> {
    let needle = b"startxref";
    let tail = data.get(data.len().saturating_sub(TAIL)..)?;
    let at = tail.windows(needle.len()).rposition(|w| w == needle)?;
    let digits: String = tail
        .get(at + needle.len()..)?
        .iter()
        .skip_while(|b| b.is_ascii_whitespace())
        .take_while(|b| b.is_ascii_digit())
        .map(|b| char::from(*b))
        .collect();
    digits.parse().ok()
}

/// The file's bytes with every layer but `keep` switched off: the same file,
/// and after it a new catalog and the table that names it, the way a PDF
/// editor saves a change without rewriting what was there. `content`, when
/// given, takes the place of the page's drawing instructions.
fn only(
    pdf: &Pdf,
    page: &Page<'_>,
    doc: &AiArtboard,
    keep: usize,
    content: Option<Vec<u8>>,
    forms: Vec<Rewritten>,
) -> Result<Vec<u8>, MediaError> {
    let data = pdf.data().as_ref();
    let root = pdf.xref().root_id();
    let catalog: Dict<'_> = pdf.xref().get(root).unwrap_or_default();
    let (Some(pages), Some(previous)) = (catalog.get_ref("Pages"), startxref(data)) else {
        return Err(bad("the layers can't be told apart"));
    };
    let list = |layers: &mut dyn Iterator<Item = &AiLayer>| {
        let refs: Vec<String> = layers
            .map(|l| format!("{} {} R", l.switch.0, l.switch.1))
            .collect();
        refs.join(" ")
    };
    let all = list(&mut doc.layers.iter());
    let on = list(&mut doc.layers.iter().skip(keep).take(1));
    let off = list(
        &mut doc
            .layers
            .iter()
            .enumerate()
            .filter_map(|(i, l)| (i != keep).then_some(l)),
    );

    let ObjectIdentifier {
        obj_number: number,
        gen_number: generation,
    } = root;
    let mut objects = vec![(
        number,
        generation,
        format!(
            "<</Type/Catalog/Pages {} {} R\
             /OCProperties<</OCGs[{all}]/D<</ON[{on}]/OFF[{off}]>>>>>>",
            pages.obj_number, pages.gen_number,
        )
        .into_bytes(),
    )];
    if let Some(content) = content {
        // The first of the page's streams holds all of it, and the rest are
        // left empty.
        for (at, (n, g)) in contents(page).into_iter().enumerate() {
            let body: &[u8] = if at == 0 { &content } else { &[] };
            let mut object = format!("<</Length {}>>\nstream\n", body.len()).into_bytes();
            object.extend_from_slice(body);
            object.extend_from_slice(b"\nendstream");
            objects.push((n, g, object));
        }
    }
    objects.extend(forms);

    let mut budget = Budget::new(LIMITS);
    let more: usize = objects.iter().map(|(.., body)| body.len() + 64).sum();
    let mut out = budget.vec_with_capacity::<u8>(data.len() + more + 512)?;
    out.extend_from_slice(data);
    out.push(b'\n');
    let mut table = String::from("xref\n");
    for (n, g, body) in &objects {
        table.push_str(&format!("{n} 1\n{:010} {g:05} n \n", out.len()));
        out.extend_from_slice(format!("{n} {g} obj\n").as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let size = objects
        .iter()
        .map(|(n, ..)| i64::from(*n) + 1)
        .max()
        .unwrap_or(1);
    let at = out.len();
    out.extend_from_slice(
        format!(
            "{table}trailer\n<</Size {size}/Root {number} {generation} R/Prev {previous}>>\n\
             startxref\n{at}\n%%EOF\n",
        )
        .as_bytes(),
    );
    Ok(out)
}

/// The objects that hold the page's drawing instructions.
fn contents(page: &Page<'_>) -> Vec<(i32, i32)> {
    let raw = page.raw();
    if let Some(one) = raw.get_ref("Contents") {
        return vec![(one.obj_number, one.gen_number)];
    }
    raw.get::<Array<'_>>("Contents")
        .map(|list| {
            list.raw_iter()
                .filter_map(|item| item.as_obj_ref())
                .map(|r| (r.obj_number, r.gen_number))
                .collect()
        })
        .unwrap_or_default()
}

/// The page's instructions with the painting of every run of layer `keep`
/// but `run` taken out, or `None` for a layer of one run, or one whose
/// drawing can't be read.
fn one_run(page: &Page<'_>, doc: &AiArtboard, keep: usize, run: u32) -> Option<Vec<u8>> {
    let layer = doc.layers.get(keep)?;
    if layer.blends.len() < 2 {
        return None;
    }
    let data = page.page_stream()?;
    let ops = runs::ops(data)?;
    let paints = layer_paints(page, data, &ops, layer.switch);
    let refs: Vec<&runs::Paint> = paints.iter().collect();
    let (_, of) = runs::runs(&refs);
    let drop: Vec<usize> = paints
        .iter()
        .zip(&of)
        .filter(|(_, r)| u32::try_from(**r).ok() != Some(run))
        .map(|(paint, _)| paint.op)
        .collect();
    Some(runs::without(data, &ops, &drop))
}

/// The private copy, read and found to agree with the PDF: its tree, its
/// top-level layers, the shift that takes its points to the page's, where
/// each painting instruction of the page paints, and each layer's painting
/// instructions.
struct Agreed {
    tree: private::Tree,
    tops: Vec<usize>,
    shift: (f64, f64),
    points: sublayers::Painted,
    paints: Vec<Vec<runs::Paint>>,
}

/// [`Agreed`], or `None` when the document has no private copy to read, or it
/// does not agree with the PDF.
fn agreed(pdf: &Pdf, page: &Page<'_>, doc: &AiArtboard) -> Option<Agreed> {
    let text = private::text(pdf)?;
    let tree = private::tree(&text)?;
    drop(text);
    // The private copy's top-level layers are the PDF's, in the same order.
    let tops: Vec<usize> = (0..tree.nodes.len())
        .filter(|n| tree.nodes.get(*n).is_some_and(|n| n.parent.is_none()))
        .collect();
    let same = tops.len() == doc.layers.len()
        && tops.iter().zip(&doc.layers).all(|(n, layer)| {
            tree.nodes
                .get(*n)
                .is_some_and(|n| n.name.trim() == layer.name.trim())
        });
    if !same {
        return None;
    }
    let data = page.page_stream()?;
    let ops = runs::ops(data)?;
    let points = sublayers::painted_points(page, data, &ops);
    let paints: Vec<Vec<runs::Paint>> = doc
        .layers
        .iter()
        .map(|layer| layer_paints(page, data, &ops, layer.switch))
        .collect();
    let sides: Vec<_> = tops
        .iter()
        .zip(&paints)
        .map(|(top, list)| {
            let a = tree
                .leaves
                .iter()
                .filter(|leaf| tree.top(leaf.node) == *top)
                .map(|leaf| leaf.at.map(|[x, y]| hayro::kurbo::Point::new(x, y)))
                .collect();
            let b = list
                .iter()
                .flat_map(|paint| {
                    points
                        .get(&paint.op)
                        .map(|l| l.iter().map(|s| s.at).collect::<Vec<_>>())
                        .unwrap_or_default()
                })
                .collect();
            (a, b)
        })
        .collect();
    let shift = sublayers::shift(&sides)?;
    Some(Agreed {
        tree,
        tops,
        shift,
        points,
        paints,
    })
}

/// Each layer of `doc` cut along its sublayers: the tree of layers, and for
/// each top-level layer that could be cut, its pieces and which piece each of
/// its painting instructions is in. `None` when the document has no private
/// copy to read, or it does not agree with the PDF.
#[allow(clippy::type_complexity)]
fn cut(
    pdf: &Pdf,
    page: &Page<'_>,
    doc: &AiArtboard,
    groups: bool,
) -> Option<(
    private::Tree,
    Vec<usize>,
    Vec<Option<(sublayers::Cut, Vec<runs::Paint>)>>,
)> {
    let Agreed {
        tree,
        tops,
        shift,
        points,
        paints,
    } = agreed(pdf, page, doc)?;
    let cuts = tops
        .iter()
        .zip(paints)
        .map(|(top, list)| {
            // Only a group inside is no sublayer to cut along.
            let inside = tree
                .nodes
                .iter()
                .any(|n| n.parent == Some(*top) && (groups || n.kind == private::Kind::Layer));
            if !inside {
                return None;
            }
            let cut = sublayers::pieces(&tree, *top, &list, &points, shift, groups)?;
            Some((cut, list))
        })
        .collect();
    Some((tree, tops, cuts))
}

/// The layers and groups inside top-level layer `top`, in the order they
/// start, and each as [`AiLayer::sublayers`] lists it.
fn inside(tree: &private::Tree, top: usize) -> (Vec<usize>, Vec<AiSublayer>) {
    let nodes: Vec<usize> = (0..tree.nodes.len())
        .filter(|n| *n != top && tree.top(*n) == top)
        .collect();
    let local = |node: usize| {
        nodes
            .iter()
            .position(|n| *n == node)
            .and_then(|at| u32::try_from(at).ok())
    };
    let list = nodes
        .iter()
        .filter_map(|n| tree.nodes.get(*n))
        .map(|n| AiSublayer {
            name: n.name.clone(),
            visible: n.visible,
            parent: n.parent.filter(|p| *p != top).and_then(local),
            kind: match n.kind {
                private::Kind::Layer => AiKind::Layer,
                private::Kind::Group => AiKind::Group,
                private::Kind::ClipGroup => AiKind::ClipGroup,
                private::Kind::LivePaint => AiKind::LivePaint,
            },
        })
        .collect();
    (nodes, list)
}

/// The paths of layer `keep` as the PDF paints them, flattened as
/// [`sublayers::flattened`] has them: where each starts, the layer or group
/// holding it, counted through [`AiLayer::sublayers`] (`None` for the
/// top-level layer itself, or when the private copy can't tell), and its
/// blend mode.
#[allow(clippy::type_complexity)]
fn objects(
    pdf: &Pdf,
    page: &Page<'_>,
    doc: &AiArtboard,
    keep: usize,
) -> Option<(sublayers::Starts, Vec<Option<u32>>, Vec<String>)> {
    let data = page.page_stream()?;
    let ops = runs::ops(data)?;
    let agreed = agreed(pdf, page, doc);
    let paints = match &agreed {
        Some(agreed) => agreed.paints.get(keep)?.clone(),
        None => layer_paints(page, data, &ops, doc.layers.get(keep)?.switch),
    };
    let points = match &agreed {
        Some(agreed) => agreed.points.clone(),
        None => sublayers::painted_points(page, data, &ops),
    };
    let (b, of, _) = sublayers::flattened(&paints, &points);
    let blends = of
        .iter()
        .map(|at| paints.get(*at).map(|p| p.blend.clone()).unwrap_or_default())
        .collect();
    let held = agreed.and_then(|agreed| {
        let top = *agreed.tops.get(keep)?;
        let (nodes, _) = inside(&agreed.tree, top);
        let by = |leaf: &private::Leaf| leaf.object;
        let owner = sublayers::owners(&agreed.tree, top, &b, agreed.shift, by, false)?;
        let local = |node: Option<usize>| {
            let at = nodes.iter().position(|n| Some(*n) == node)?;
            u32::try_from(at).ok()
        };
        Some(owner.into_iter().map(local).collect())
    });
    let held = held.unwrap_or_else(|| vec![None; b.len()]);
    Some((b, held, blends))
}

/// Fill in each layer's sublayers and pieces, where it can be cut.
fn describe_sublayers(pdf: &Pdf, doc: &mut AiDocument, groups: bool) {
    for (artboard, board) in (0u32..).zip(doc.artboards.iter_mut()) {
        if let Ok(page) = page(pdf, artboard) {
            describe_board(pdf, (page, artboard), board, groups);
        }
    }
}

fn describe_board(pdf: &Pdf, (page, artboard): (&Page<'_>, u32), doc: &mut AiArtboard, groups: bool) {
    let Some((tree, tops, cuts)) = cut(pdf, page, doc, groups) else {
        return;
    };
    let whole = doc.clone();
    for (keep, ((layer, top), cut)) in doc.layers.iter_mut().zip(tops).zip(cuts).enumerate() {
        // The layers and groups inside this one, numbered in the order they
        // start.
        let (nodes, list) = inside(&tree, top);
        layer.sublayers = list;
        let Some((cut, paints)) = cut else {
            continue;
        };
        // Where each piece paints, as reading it works it out.
        let bounds = |piece: usize| {
            let piece = u32::try_from(piece).ok()?;
            let (content, forms) = piece_of(pdf, page, &cut, &paints, piece)?;
            let bytes = only(pdf, page, &whole, keep, Some(content), forms).ok()?;
            let alone = Pdf::new(bytes).ok()?;
            piece_box_of(&alone, artboard, &whole).ok()
        };
        let boxes: Vec<Option<[u32; 4]>> = (0..cut.pieces.len()).map(bounds).collect();
        let local = |node: usize| {
            nodes
                .iter()
                .position(|n| *n == node)
                .and_then(|at| u32::try_from(at).ok())
        };
        layer.pieces = cut
            .pieces
            .into_iter()
            .zip(boxes)
            .map(|(piece, bounds)| AiPiece {
                sublayer: local(piece.node),
                blend: piece.blend,
                bounds,
            })
            .collect();
    }
}

/// An object written again: its number, generation and body.
type Rewritten = (i32, i32, Vec<u8>);

/// The page's instructions with the painting of every piece of a layer but
/// `piece` taken out, and the forms holding objects of several pieces written
/// again with theirs taken out: of a layer already cut into `cut`, whose
/// painting instructions are `paints`. `None` when there is no such piece.
fn piece_of(
    pdf: &Pdf,
    page: &Page<'_>,
    cut: &sublayers::Cut,
    paints: &[runs::Paint],
    piece: u32,
) -> Option<(Vec<u8>, Vec<Rewritten>)> {
    let piece = usize::try_from(piece)
        .ok()
        .filter(|p| *p < cut.pieces.len())?;
    let data = page.page_stream()?;
    let ops = runs::ops(data)?;
    // Each instruction of the layer goes when nothing it paints is in the
    // piece. One that paints some of it stays, and inside its forms the
    // rest goes.
    let mut drop: Vec<usize> = Vec::new();
    let mut inner: std::collections::BTreeMap<(i32, i32), Vec<usize>> =
        std::collections::BTreeMap::new();
    let mut of_paint: Vec<Vec<usize>> = vec![Vec::new(); paints.len()];
    for (j, at) in cut.of.iter().enumerate() {
        if let Some(list) = of_paint.get_mut(*at) {
            list.push(j);
        }
    }
    for (paint, mine) in paints.iter().zip(&of_paint) {
        let kept = mine.iter().filter(|j| cut.which.get(**j) == Some(&piece));
        match kept.count() {
            0 => drop.push(paint.op),
            n if n == mine.len() => {}
            _ => {
                for j in mine.iter().filter(|j| cut.which.get(**j) != Some(&piece)) {
                    if let Some((form, index)) = cut.spots.get(*j).and_then(|s| s.inside.last()) {
                        inner.entry(*form).or_default().push(*index);
                    }
                }
            }
        }
    }
    drop.sort_unstable();
    let mut forms = Vec::new();
    for ((number, generation), mut gone) in inner {
        gone.sort_unstable();
        gone.dedup();
        let id = ObjectIdentifier::new(number, generation);
        let stream: Stream<'_> = pdf.xref().get(id)?;
        let body = stream.decoded().ok()?;
        let form_ops = runs::ops(&body)?;
        let body = runs::without(&body, &form_ops, &gone);
        forms.push((number, generation, restream(stream.dict().data(), &body)?));
    }
    Some((runs::without(data, &ops, &drop), forms))
}

/// A stream object of dictionary `dict`, as the file has it, holding `body`
/// unpacked: the dictionary loses its length and packing, and gets the new
/// length.
fn restream(dict: &[u8], body: &[u8]) -> Option<Vec<u8>> {
    let inner = dict.strip_prefix(b"<<")?;
    let end = inner.len().checked_sub(2)?;
    let inner = inner.get(..end).filter(|_| inner.ends_with(b">>"))?;
    let mut kept: Vec<u8> = Vec::with_capacity(inner.len());
    let mut at = 0;
    while at < inner.len() {
        let Some(&b) = inner.get(at) else { break };
        if b.is_ascii_whitespace() {
            at += 1;
            continue;
        }
        let key_end = pdf_token_end(inner, at)?;
        let value_start = skip_space(inner, key_end);
        let mut value_end = pdf_token_end(inner, value_start)?;
        // An indirect value: two numbers and R.
        let after = skip_space(inner, value_end);
        if let Some(second) = pdf_token_end(inner, after) {
            let r = skip_space(inner, second);
            if inner.get(r) == Some(&b'R')
                && inner
                    .get(value_start..value_end)?
                    .iter()
                    .all(u8::is_ascii_digit)
                && inner.get(after..second)?.iter().all(u8::is_ascii_digit)
            {
                value_end = r + 1;
            }
        }
        let key = inner.get(at..key_end)?;
        if !matches!(key, b"/Length" | b"/Filter" | b"/DecodeParms") {
            kept.extend_from_slice(inner.get(at..value_end)?);
            kept.push(b' ');
        }
        at = value_end;
    }
    let mut out = format!(
        "<<{}/Length {}>>\nstream\n",
        String::from_utf8_lossy(&kept),
        body.len()
    )
    .into_bytes();
    out.extend_from_slice(body);
    out.extend_from_slice(b"\nendstream");
    Some(out)
}

fn skip_space(data: &[u8], mut at: usize) -> usize {
    while data.get(at).is_some_and(u8::is_ascii_whitespace) {
        at += 1;
    }
    at
}

/// Where the PDF object starting at `at` ends: a name, number or keyword, a
/// string, or a dictionary or array, nested.
fn pdf_token_end(data: &[u8], at: usize) -> Option<usize> {
    let first = *data.get(at)?;
    let delimiter = |b: u8| b.is_ascii_whitespace() || b"()<>[]{}/%".contains(&b);
    match first {
        b'/' => {
            let mut end = at + 1;
            while data.get(end).is_some_and(|b| !delimiter(*b)) {
                end += 1;
            }
            Some(end)
        }
        b'(' => {
            let (mut depth, mut end) = (0usize, at);
            while let Some(&b) = data.get(end) {
                end += 1;
                match b {
                    b'\\' => end += 1,
                    b'(' => depth += 1,
                    b')' => {
                        depth -= 1;
                        if depth == 0 {
                            return Some(end);
                        }
                    }
                    _ => {}
                }
            }
            None
        }
        b'<' if data.get(at + 1) == Some(&b'<') => {
            let mut end = at + 2;
            loop {
                end = skip_space(data, end);
                if data.get(end..end + 2) == Some(b">>") {
                    return Some(end + 2);
                }
                end = pdf_token_end(data, end)?;
            }
        }
        b'<' => Some(at + data.get(at..)?.iter().position(|b| *b == b'>')? + 1),
        b'[' => {
            let mut end = at + 1;
            loop {
                end = skip_space(data, end);
                if data.get(end) == Some(&b']') {
                    return Some(end + 1);
                }
                end = pdf_token_end(data, end)?;
            }
        }
        _ => {
            let mut end = at;
            while data.get(end).is_some_and(|b| !delimiter(*b)) {
                end += 1;
            }
            (end > at).then_some(end)
        }
    }
}

/// The painting instructions of the layer that `switch` switches, in order.
fn layer_paints(
    page: &Page<'_>,
    data: &[u8],
    ops: &[runs::Op],
    switch: (i32, i32),
) -> Vec<runs::Paint> {
    let properties = &page.resources().properties;
    runs::sections(data, ops, &page.resources().ext_g_states)
        .into_iter()
        .filter(|(key, _)| {
            properties
                .get_ref(key.as_bytes())
                .is_some_and(|r| (r.obj_number, r.gen_number) == switch)
        })
        .flat_map(|(_, list)| list)
        .collect()
}

/// Whether `pdf` is a file [`only`] made, read the way it was meant: its
/// catalog is the new one, with every layer but one switched off.
fn took(pdf: &Pdf, layers: usize) -> bool {
    let catalog: Dict<'_> = pdf.xref().get(pdf.xref().root_id()).unwrap_or_default();
    let off = catalog
        .get::<Dict<'_>>("OCProperties")
        .and_then(|all| all.get::<Dict<'_>>("D"))
        .and_then(|config| config.get::<Array<'_>>("OFF"));
    off.is_some_and(|off| off.raw_iter().count() + 1 == layers)
}

/// Each top-level layer of a document cut along its sublayers, as [`cut`]
/// gives them.
type Cuts = Vec<Option<(sublayers::Cut, Vec<runs::Paint>)>>;

/// `pdf` with only what `index` and `run` ask for left in it, as
/// [`read_layer`] takes them, or `None` when that is the whole document.
/// `cuts` is the document cut along its sublayers: worked out the first time
/// a piece asks for it, and kept for the next.
fn pick(
    pdf: &Pdf,
    artboard: u32,
    doc: &AiArtboard,
    cuts: &mut [Option<Option<Cuts>>; 2],
    index: Option<u32>,
    run: Option<u32>,
) -> Result<Option<Pdf>, MediaError> {
    let Some(index) = index.filter(|_| !doc.layers.is_empty()) else {
        return Ok(None);
    };
    let page = page(pdf, artboard)?;
    let keep = usize::try_from(index)
        .ok()
        .filter(|keep| *keep < doc.layers.len())
        .ok_or_else(|| bad("no such layer"))?;
    let (content, forms) = match run {
        Some(run) if run & PIECE != 0 => {
            let groups = opens_groups(run);
            let cuts = cuts[usize::from(!groups)]
                .get_or_insert_with(|| cut(pdf, page, doc, groups).map(|(_, _, cuts)| cuts));
            let (content, forms) = cuts
                .as_ref()
                .and_then(|cuts| cuts.get(keep))
                .and_then(Option::as_ref)
                .and_then(|(cut, paints)| piece_of(pdf, page, cut, paints, piece_index(run)))
                .ok_or_else(|| bad("the layers can't be told apart"))?;
            (Some(content), forms)
        }
        run => (run.and_then(|run| one_run(page, doc, keep, run)), Vec::new()),
    };
    let picked = Pdf::new(only(pdf, page, doc, keep, content, forms)?)
        .map_err(|_| bad("the layers can't be told apart"))?;
    if !took(&picked, doc.layers.len()) {
        return Err(bad("the layers can't be told apart"));
    }
    Ok(Some(picked))
}

fn picked(
    bytes: Vec<u8>,
    artboard: u32,
    index: Option<u32>,
    run: Option<u32>,
) -> Result<(Pdf, AiArtboard), MediaError> {
    let pdf = load(bytes)?;
    let doc = describe(&pdf, page(&pdf, artboard)?)?;
    let picked = pick(&pdf, artboard, &doc, &mut [None, None], index, run)?;
    Ok((picked.unwrap_or(pdf), doc))
}

fn draw(
    bytes: Vec<u8>,
    artboard: u32,
    index: Option<u32>,
    run: Option<u32>,
    target_width: Option<u32>,
) -> Result<DecodedFrame, MediaError> {
    let (pdf, doc) = picked(bytes, artboard, index, run)?;
    drawn(&pdf, artboard, &doc, run, target_width, None)
}

/// [`draw`], of `pdf` with what was asked for already picked out of it. A
/// piece is drawn on `bounds` when they are given and fit the document, and
/// on the box it is found to paint in when not.
fn drawn(
    pdf: &Pdf,
    artboard: u32,
    doc: &AiArtboard,
    run: Option<u32>,
    target_width: Option<u32>,
    bounds: Option<[u32; 4]>,
) -> Result<DecodedFrame, MediaError> {
    let width = target_width
        .filter(|w| *w < doc.width && *w >= 1)
        .unwrap_or(doc.width);
    let narrower = f64::from(width) / f64::from(doc.width);
    let height = ((f64::from(doc.height) * narrower).round() as u32).max(1);
    // A piece is drawn on a frame only as big as the box it paints in, so a
    // small part of a big document holds little memory.
    let region = match run {
        Some(run) if run & PIECE != 0 => {
            let fits = |[x, y, w, h]: [u32; 4]| {
                w >= 1
                    && h >= 1
                    && x.checked_add(w).is_some_and(|right| right <= doc.width)
                    && y.checked_add(h).is_some_and(|bottom| bottom <= doc.height)
            };
            let bounds = match bounds.filter(|given| fits(*given)) {
                Some(given) => given,
                None => piece_box_of(pdf, artboard, doc)?,
            };
            region_of(bounds, doc, (width, height))
        }
        _ => [0, 0, width, height],
    };
    render(pdf, artboard, (width, height), region)
}

/// `bounds`, a piece's box in the document's pixels, on a frame of the
/// document `size` wide and high: the part of it the piece is drawn on.
fn region_of(bounds: [u32; 4], doc: &AiArtboard, size: (u32, u32)) -> [u32; 4] {
    let [x, y, w, h] = bounds;
    let (width, height) = size;
    let across = |at: u32, side: u32, scale: f64, most: u32| {
        let from = ((f64::from(at) * scale).floor() as u32).min(most - 1);
        let to = ((f64::from(at + side) * scale).ceil() as u32).min(most);
        (from, to.saturating_sub(from).max(1))
    };
    let (x, w) = across(x, w, f64::from(width) / f64::from(doc.width), width);
    let (y, h) = across(y, h, f64::from(height) / f64::from(doc.height), height);
    [x, y, w, h]
}

/// The page of `pdf` fitted to a frame `size` wide and high, and the part of
/// it `region` names, left, top, width and height, kept. The whole page is
/// drawn and then cut: some drawing, such as soft masks, comes out a little
/// different when the page is moved.
fn render(
    pdf: &Pdf,
    artboard: u32,
    size: (u32, u32),
    region: [u32; 4],
) -> Result<DecodedFrame, MediaError> {
    let page = page(pdf, artboard)?;
    let (width, height) = size;
    // The renderer works on a frame of its own, so the picture is held twice
    // for a moment. A part of it is cut out in place.
    let mut budget = Budget::new(LIMITS);
    budget.take_bytes(checked_raster_bytes(
        u64::from(width),
        u64::from(height),
        4,
        2,
    )?)?;
    let (Ok(wide), Ok(high)) = (u16::try_from(width), u16::try_from(height)) else {
        return Err(bad("the artboard size is out of range"));
    };

    let mut context = RenderContext::new(wide, high);
    // An artboard is rarely a whole number of points across, so the page is
    // fitted to the frame and not scaled by one number.
    let (points_wide, points_high) = page.render_dimensions();
    let fit = Affine::scale_non_uniform(
        f64::from(width) / f64::from(points_wide).max(1.0),
        f64::from(height) / f64::from(points_high).max(1.0),
    );
    let transform = fit * page.initial_transform(true).to_kurbo();
    hayro::render_into(
        page,
        &RenderCache::new(),
        &InterpreterSettings::default(),
        &RenderSettings::default(),
        &mut context,
        transform,
    );
    context.flush();
    let mut pixmap = Pixmap::new(wide, high);
    context.render_with(
        &mut pixmap,
        &mut Resources::default(),
        RasterizerSettings {
            target_init: TargetInit::Clear(TRANSPARENT),
            ..Default::default()
        },
    );
    // A layer is mostly empty, whatever the renderer worked out about it.
    pixmap.set_may_have_transparency(true);
    let [left, top, keep_wide, keep_high] = region;
    let out_of_range = || bad("the artboard size is out of range");
    if region != [0, 0, width, height] {
        // The part kept is moved to the front of the frame, a row at a time,
        // and the rest let go, so only that part is turned out of
        // premultiplied colour.
        let (Ok(short_wide), Ok(short_high)) = (u16::try_from(keep_wide), u16::try_from(keep_high))
        else {
            return Err(out_of_range());
        };
        if left
            .checked_add(keep_wide)
            .is_none_or(|right| right > width)
            || top
                .checked_add(keep_high)
                .is_none_or(|bottom| bottom > height)
        {
            return Err(out_of_range());
        }
        let data = pixmap.data_mut();
        for y in 0..keep_high {
            let from = ((top + y) * width + left) as usize;
            let to = (y * keep_wide) as usize;
            data.copy_within(from..from + keep_wide as usize, to);
        }
        pixmap.resize(short_wide, short_high);
        pixmap.shrink_to_fit();
    }
    Ok(DecodedFrame {
        width: keep_wide,
        height: keep_high,
        rgba: pixmap.take_rgba8(ImageAlphaType::Alpha),
        format: PixelFormat::Srgb8,
    })
}

/// How many of the document's pixels across one pixel of the small drawing
/// a piece's box is found on is.
const BOX_STEP: u32 = 4;

/// How many pixels of the small drawing a piece's box takes in all round
/// beyond what it shows painted, for the faint edges it misses.
const BOX_MARGIN: u32 = 3;

/// Where `pdf`, one piece of a layer of `doc`, paints: left, top, width and
/// height in the document's pixels, found on a drawing [`BOX_STEP`] times
/// smaller and [`BOX_MARGIN`] of its pixels wider all round. A piece that paints nothing
/// has a box of one pixel at the corner.
fn piece_box_of(pdf: &Pdf, artboard: u32, doc: &AiArtboard) -> Result<[u32; 4], MediaError> {
    // Something too small to show on the small drawing is looked for on one
    // the document's size.
    for step in [BOX_STEP, 1] {
        if let Some(found) = painted_box(pdf, artboard, doc, step)? {
            return Ok(found);
        }
    }
    Ok([0, 0, 1, 1])
}

/// Where `pdf` paints on a drawing `step` times smaller than `doc`, in the
/// document's pixels and [`BOX_MARGIN`] of the drawing's wider all round.
/// `None` when nothing shows.
fn painted_box(
    pdf: &Pdf,
    artboard: u32,
    doc: &AiArtboard,
    step: u32,
) -> Result<Option<[u32; 4]>, MediaError> {
    let width = doc.width.div_ceil(step).max(1);
    let height =
        ((f64::from(doc.height) * f64::from(width) / f64::from(doc.width)).round() as u32).max(1);
    let small = render(pdf, artboard, (width, height), [0, 0, width, height])?;
    let (mut left, mut top, mut right, mut bottom) = (u32::MAX, u32::MAX, 0, 0);
    for (at, px) in small.rgba.chunks_exact(4).enumerate() {
        if px.get(3).is_some_and(|a| *a > 0) {
            let at = u32::try_from(at).unwrap_or(u32::MAX);
            let (x, y) = (at % width, at / width);
            left = left.min(x);
            top = top.min(y);
            right = right.max(x + 1);
            bottom = bottom.max(y + 1);
        }
    }
    if left >= right || top >= bottom {
        return Ok(None);
    }
    let (sx, sy) = (
        f64::from(doc.width) / f64::from(width),
        f64::from(doc.height) / f64::from(height),
    );
    let x0 = (f64::from(left.saturating_sub(BOX_MARGIN)) * sx).floor() as u32;
    let y0 = (f64::from(top.saturating_sub(BOX_MARGIN)) * sy).floor() as u32;
    let x1 = ((f64::from(right + BOX_MARGIN) * sx).ceil() as u32).min(doc.width);
    let y1 = ((f64::from(bottom + BOX_MARGIN) * sy).ceil() as u32).min(doc.height);
    Ok(Some([
        x0,
        y0,
        x1.saturating_sub(x0).max(1),
        y1.saturating_sub(y0).max(1),
    ]))
}

#[cfg(any(test, feature = "test-fixtures"))]
pub mod fixture {
    #[derive(Debug, Clone)]
    pub struct Layer {
        pub name: String,
        /// Top, left, bottom, right, in pixels from the top left.
        pub rect: [u32; 4],
        /// Red, green and blue from 0 to 255.
        pub colour: [u8; 3],
        pub visible: bool,
        /// A small green square at its top left corner, and then the layer's
        /// own colour over it in Screen: a layer of two runs.
        pub screen: bool,
        /// Rectangles in sublayers of their own, drawn over the layer's own
        /// one. A document with any carries Illustrator's private copy,
        /// which says which sublayer each is in.
        pub sublayers: Vec<Sublayer>,
    }

    #[derive(Debug, Clone)]
    pub struct Sublayer {
        pub name: String,
        /// As [`Layer::rect`].
        pub rect: [u32; 4],
        pub colour: [u8; 3],
        pub visible: bool,
    }

    impl Layer {
        #[must_use]
        pub fn solid(name: &str, rect: [u32; 4], colour: [u8; 3]) -> Self {
            Self {
                name: name.to_owned(),
                rect,
                colour,
                visible: true,
                screen: false,
                sublayers: Vec::new(),
            }
        }
    }

    #[must_use]
    pub fn document(width: u32, height: u32, layers: &[Layer]) -> Vec<u8> {
        artboards(&[(width, height, layers)])
    }

    #[must_use]
    pub fn artboards(boards: &[(u32, u32, &[Layer])]) -> Vec<u8> {
        // Objects 1 and 2 are the catalog and the page list, then each page
        // and what it draws. The layers' switches come after all of those.
        let all: Vec<&Layer> = boards.iter().flat_map(|board| board.2).collect();
        let switch = |i: usize| format!("{} 0 R", 3 + 2 * boards.len() + i);
        let refs = |want: bool| {
            let listed = all.iter().enumerate();
            let refs: Vec<String> = listed
                .filter(|(_, l)| l.visible == want)
                .map(|(i, _)| switch(i))
                .collect();
            refs.join(" ")
        };
        let every: Vec<String> = (0..all.len()).map(switch).collect();
        let kids: Vec<String> = (0..boards.len())
            .map(|i| format!("{} 0 R", 3 + 2 * i))
            .collect();
        let mut objects = vec![
            format!(
                "<</Type/Catalog/Pages 2 0 R/OCProperties<</OCGs[{}]/D<</ON[{}]/OFF[{}]>>>>>>",
                every.join(" "),
                refs(true),
                refs(false),
            ),
            format!(
                "<</Type/Pages/Kids[{}]/Count {}>>",
                kids.join(" "),
                kids.len()
            ),
        ];
        // Illustrator's own copy, when there are sublayers to tell apart: the
        // object after the switches, named by the first page.
        let private = all.iter().any(|l| !l.sublayers.is_empty());
        let mut text = String::from("%!PS-Adobe-3.0\n%%Creator: Adobe Illustrator(R) 24.0\n");
        let mut first = 0;
        for (width, height, layers) in boards {
            let (width, height) = (*width, *height);
            let properties: Vec<String> = (0..layers.len())
                .map(|i| format!("/MC{i} {}", switch(first + i)))
                .collect();
            let piece_info = if private && first == 0 {
                format!(
                    "/PieceInfo<</Illustrator<</Private<</AIPrivateData1 {} 0 R>>>>>>",
                    3 + 2 * boards.len() + all.len()
                )
            } else {
                String::new()
            };
            objects.push(format!(
                "<</Type/Page/Parent 2 0 R/MediaBox[0 0 {width} {height}]/Contents {} 0 R{piece_info}\
                 /Resources<</ExtGState<</GS9<</BM/Screen>>>>/Properties<<{}>>>>>>",
                objects.len() + 2,
                properties.join(""),
            ));
            // A rectangle as the PDF draws it, and as Illustrator's copy has it.
            let rect = |[top, left, bottom, right]: [u32; 4], colour: [u8; 3]| {
                let [red, green, blue] = colour.map(|c| f64::from(c) / 255.0);
                // A PDF measures up from the bottom left.
                let (low, wide, high) = (
                    height.saturating_sub(bottom),
                    right.saturating_sub(left),
                    bottom.saturating_sub(top),
                );
                let up = low + high;
                (
                    format!("{red} {green} {blue} rg\n{left} {low} {wide} {high} re\nf\n"),
                    format!("{left} {low} m\n{right} {low} L\n{right} {up} L\n{left} {up} L\nf\n"),
                )
            };
            let mut content = String::new();
            for (i, layer) in layers.iter().enumerate() {
                text.push_str(&format!(
                    "%AI5_BeginLayer\n{} 1 1 1 0 0 1 3 79 79 255 0 50 0 Lb\n({}) Ln\n",
                    u8::from(layer.visible),
                    layer.name
                ));
                let (square, end) = if layer.screen {
                    let [top, left, ..] = layer.rect;
                    let row = height.saturating_sub(top + 1);
                    text.push_str(&format!("{left} {row} m\nf\n"));
                    (
                        format!("0 1 0 rg\n{left} {row} 1 1 re\nf\nq /GS9 gs\n"),
                        "Q\n",
                    )
                } else {
                    (String::new(), "")
                };
                let (drawn, kept) = rect(layer.rect, layer.colour);
                text.push_str(&kept);
                let mut inside = String::new();
                for sub in &layer.sublayers {
                    let (drawn, kept) = rect(sub.rect, sub.colour);
                    inside.push_str(&drawn);
                    text.push_str(&format!(
                        "%AI5_BeginLayer\n{} 1 1 1 0 0 1 3 79 79 255 0 50 0 Lb\n({}) Ln\n{kept}\
                         %AI5_EndLayer--\n",
                        u8::from(sub.visible),
                        sub.name
                    ));
                }
                text.push_str("%AI5_EndLayer--\n");
                content.push_str(&format!(
                    "/OC /MC{i} BDC\n{square}{drawn}{end}{inside}EMC\n",
                ));
            }
            objects.push(format!(
                "<</Length {}>>\nstream\n{content}endstream",
                content.len()
            ));
            first += layers.len();
        }
        text.push_str("%%PageTrailer\n");
        for layer in &all {
            // The name as Illustrator writes one: UTF-16 behind its mark.
            let name: String = std::iter::once(0xfeff)
                .chain(layer.name.encode_utf16())
                .map(|unit| format!("{unit:04X}"))
                .collect();
            objects.push(format!("<</Type/OCG/Name<{name}>>>"));
        }
        if private {
            objects.push(format!(
                "<</Length {}>>\nstream\n{text}endstream",
                text.len()
            ));
        }

        let mut out = b"%PDF-1.5\n".to_vec();
        let mut offsets = Vec::new();
        for (i, object) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{object}\nendobj\n", i + 1).as_bytes());
        }
        let table = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n", objects.len() + 1).as_bytes());
        out.extend_from_slice(b"0000000000 65535 f \n");
        for offset in offsets {
            out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<</Size {}/Root 1 0 R>>\nstartxref\n{table}\n%%EOF\n",
                objects.len() + 1
            )
            .as_bytes(),
        );
        out
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::fixture::{artboards, document, Layer};
    use super::*;

    const RED: [u8; 3] = [255, 0, 0];
    const BLUE: [u8; 3] = [0, 0, 255];

    fn px(frame: &DecodedFrame, x: usize, y: usize) -> [u8; 4] {
        let at = (y * frame.width as usize + x) * 4;
        [
            frame.rgba[at],
            frame.rgba[at + 1],
            frame.rgba[at + 2],
            frame.rgba[at + 3],
        ]
    }

    fn sample() -> Vec<u8> {
        let mut hidden = Layer::solid("Guide", [0, 0, 2, 2], [0, 255, 0]);
        hidden.visible = false;
        let layers = [
            Layer::solid("Background", [0, 0, 6, 8], RED),
            Layer::solid("Hat \u{00e9}", [1, 2, 3, 6], BLUE),
            hidden,
        ];
        document(8, 6, &layers)
    }

    pub(super) fn with_sublayers() -> Vec<u8> {
        use super::fixture::Sublayer;
        let sub = |name: &str, rect, colour, visible| Sublayer {
            name: name.to_owned(),
            rect,
            colour,
            visible,
        };
        let mut figure = Layer::solid("Figure", [0, 0, 2, 2], RED);
        figure.sublayers = vec![
            sub("Body", [1, 2, 3, 6], BLUE, true),
            sub("Hat", [4, 0, 6, 3], [0, 255, 0], false),
        ];
        document(8, 6, &[Layer::solid("Back", [0, 0, 6, 8], RED), figure])
    }

    #[test]
    fn a_layer_is_cut_along_its_sublayers_and_each_piece_drawn_alone() {
        let bytes = with_sublayers();
        let (pdf, mut doc) = parse(bytes.clone()).unwrap();
        assert!(
            doc.artboards[0].layers.iter().all(|l| l.pieces.is_empty()),
            "only when asked"
        );
        describe_sublayers(&pdf, &mut doc, true);
        let figure = &doc.artboards[0].layers[1];
        let names: Vec<(&str, bool, Option<u32>)> = figure
            .sublayers
            .iter()
            .map(|s| (s.name.as_str(), s.visible, s.parent))
            .collect();
        assert_eq!(names, [("Body", true, None), ("Hat", false, None)]);
        let owners: Vec<Option<u32>> = figure.pieces.iter().map(|p| p.sublayer).collect();
        assert_eq!(
            owners,
            [None, Some(0), Some(1)],
            "its own square, then each sublayer"
        );
        assert!(doc.artboards[0].layers[0].pieces.is_empty(), "a layer with no sublayers");

        let own = draw(bytes.clone(), 0, Some(1), Some(piece(0)), None).unwrap();
        assert_eq!(px(&own, 0, 0), [255, 0, 0, 255]);
        assert_eq!(px(&own, 3, 2), [0; 4], "the body is another piece");
        let body = draw(bytes.clone(), 0, Some(1), Some(piece(1)), None).unwrap();
        assert_eq!(px(&body, 3, 2), [0, 0, 255, 255]);
        assert_eq!(px(&body, 0, 0), [0; 4]);
        let hat = draw(bytes.clone(), 0, Some(1), Some(piece(2)), None).unwrap();
        assert_eq!(px(&hat, 1, 5), [0, 255, 0, 255]);
        assert_eq!(px(&hat, 3, 2), [0; 4]);
        assert!(draw(bytes.clone(), 0, Some(1), Some(piece(3)), None).is_err());
        assert!(
            draw(bytes, 0, Some(0), Some(piece(0)), None).is_err(),
            "Back is not cut"
        );
    }

    #[test]
    fn a_layer_of_sublayers_alone_cuts_the_same_either_way() {
        let bytes = with_sublayers();
        let (pdf, doc) = parse(bytes.clone()).unwrap();
        let (mut deep, mut shallow) = (doc.clone(), doc);
        describe_sublayers(&pdf, &mut deep, true);
        describe_sublayers(&pdf, &mut shallow, false);
        assert_eq!(deep, shallow);
        for p in 0..3 {
            let a = draw(bytes.clone(), 0, Some(1), Some(piece(p)), None).unwrap();
            let b = draw(bytes.clone(), 0, Some(1), Some(sublayer_piece(p)), None).unwrap();
            assert_eq!(a.rgba, b.rgba, "piece {p}");
        }
        assert_eq!(piece_index(sublayer_piece(2)), 2);
        assert!(!opens_groups(sublayer_piece(2)) && opens_groups(piece(2)));
        assert!(is_piece(sublayer_piece(0)));
    }

    #[test]
    fn without_a_private_copy_nothing_is_cut() {
        let (pdf, mut doc) = parse(sample()).unwrap();
        describe_sublayers(&pdf, &mut doc, true);
        assert!(doc.artboards[0].layers.iter().all(|l| l.pieces.is_empty()));
    }

    #[test]
    fn the_layer_list_carries_names_and_switches_bottom_first() {
        let (_, doc) = parse(sample()).unwrap();
        let doc = &doc.artboards[0];
        assert_eq!((doc.width, doc.height), (8, 6));
        let layers: Vec<(&str, bool)> = doc
            .layers
            .iter()
            .map(|l| (l.name.as_str(), l.visible))
            .collect();
        assert_eq!(
            layers,
            [
                ("Background", true),
                ("Hat \u{00e9}", true),
                ("Guide", false)
            ]
        );
    }

    #[test]
    fn a_layer_is_drawn_alone_where_it_sat() {
        let frame = draw(sample(), 0, Some(1), None, None).unwrap();
        assert_eq!((frame.width, frame.height), (8, 6));
        assert_eq!(px(&frame, 2, 1), [0, 0, 255, 255]);
        assert_eq!(px(&frame, 5, 2), [0, 0, 255, 255]);
        assert_eq!(px(&frame, 0, 0), [0; 4], "the background is another layer");
        assert_eq!(px(&frame, 2, 3), [0; 4], "below the square is empty");

        let hidden = draw(sample(), 0, Some(2), None, None).unwrap();
        assert_eq!(px(&hidden, 1, 1), [0, 255, 0, 255]);
        assert_eq!(px(&hidden, 4, 4), [0; 4]);

        assert!(matches!(
            draw(sample(), 0, Some(3), None, None),
            Err(MediaError::Ai(_))
        ));
    }

    #[test]
    fn the_whole_artboard_is_drawn_as_the_file_has_it() {
        let frame = draw(sample(), 0, None, None, None).unwrap();
        assert_eq!(px(&frame, 2, 1), [0, 0, 255, 255]);
        assert_eq!(
            px(&frame, 0, 0),
            [255, 0, 0, 255],
            "the hidden layer stays hidden"
        );
    }

    #[test]
    fn each_artboard_is_listed_and_drawn_on_its_own() {
        let small = [Layer::solid("Dot", [1, 1, 3, 3], BLUE)];
        let wide = [Layer::solid("Sky", [0, 0, 6, 8], RED)];
        let bytes = artboards(&[(8, 6, &wide), (4, 4, &small)]);
        let (_, doc) = parse(bytes.clone()).unwrap();
        let boards: Vec<(u32, u32, &str)> = doc
            .artboards
            .iter()
            .map(|a| (a.width, a.height, a.layers[0].name.as_str()))
            .collect();
        assert_eq!(boards, [(8, 6, "Sky"), (4, 4, "Dot")]);

        let frame = draw(bytes.clone(), 1, Some(0), None, None).unwrap();
        assert_eq!((frame.width, frame.height), (4, 4));
        assert_eq!(px(&frame, 1, 1), [0, 0, 255, 255]);
        assert_eq!(px(&frame, 0, 0), [0; 4]);
        assert!(matches!(
            draw(bytes, 2, None, None, None),
            Err(MediaError::Ai(_))
        ));
    }

    #[test]
    fn a_layer_of_two_blend_modes_is_drawn_a_run_at_a_time() {
        let mut hat = Layer::solid("Hat", [1, 2, 3, 6], BLUE);
        hat.screen = true;
        let layers = [Layer::solid("Background", [0, 0, 6, 8], RED), hat];
        let bytes = document(8, 6, &layers);
        let (_, doc) = parse(bytes.clone()).unwrap();
        let blends: Vec<&[String]> = doc.artboards[0].layers.iter().map(|l| l.blends.as_slice()).collect();
        assert_eq!(
            blends,
            [
                &["Normal".to_owned()][..],
                &["Normal".to_owned(), "Screen".to_owned()]
            ]
        );

        let normal = draw(bytes.clone(), 0, Some(1), Some(0), None).unwrap();
        assert_eq!(
            px(&normal, 2, 1),
            [0, 255, 0, 255],
            "the square is the first run"
        );
        assert_eq!(px(&normal, 4, 2), [0; 4], "the Screen run is left out");

        let screen = draw(bytes.clone(), 0, Some(1), Some(1), None).unwrap();
        assert_eq!(
            px(&screen, 4, 2),
            [0, 0, 255, 255],
            "on its own it is its own colour"
        );
        assert_eq!(
            px(&screen, 2, 1),
            [0, 0, 255, 255],
            "and the square is left out"
        );

        let whole = draw(bytes, 0, Some(1), None, None).unwrap();
        assert_eq!(px(&whole, 4, 2), [0, 0, 255, 255]);
    }

    #[test]
    fn a_narrower_frame_is_drawn_small_and_keeps_its_shape() {
        let frame = draw(sample(), 0, Some(0), None, Some(4)).unwrap();
        assert_eq!((frame.width, frame.height), (4, 3));
        assert_eq!(px(&frame, 3, 2), [255, 0, 0, 255]);
        assert_eq!(draw(sample(), 0, Some(0), None, Some(64)).unwrap().width, 8);
    }

    #[test]
    fn a_file_with_no_layers_to_tell_apart_is_one_picture() {
        let bytes = String::from_utf8(sample())
            .unwrap()
            .replace("/Properties", "/Propertiez");
        let (_, doc) = parse(bytes.clone().into_bytes()).unwrap();
        assert!(doc.artboards[0].layers.is_empty());
        let frame = draw(bytes.into_bytes(), 0, Some(0), None, None).unwrap();
        assert_eq!(px(&frame, 0, 5), [255, 0, 0, 255]);
    }

    #[test]
    fn what_is_not_read_is_refused_by_name() {
        assert!(matches!(
            parse(b"%!PS-Adobe-3.0\n%%Creator: Adobe Illustrator(R) 8.0\n".to_vec()),
            Err(MediaError::Ai(_))
        ));
        let huge = document(40_000, 6, &[Layer::solid("Wide", [0, 0, 6, 8], RED)]);
        assert!(matches!(parse(huge), Err(MediaError::Ai(_))));
    }

    /// A file is a stranger's bytes: cut short anywhere, or with any one byte
    /// changed, it reads or it errors. It never panics and never hangs.
    #[test]
    fn a_damaged_file_errors_and_never_panics() {
        let good = sample();
        let read_all = |bytes: &[u8]| {
            for index in [None, Some(0), Some(2)] {
                let _ = guarded(|| draw(bytes.to_vec(), 0, index, None, None));
            }
        };
        for cut in (0..good.len()).step_by(7) {
            read_all(&good[..cut]);
        }
        for at in (0..good.len()).step_by(3) {
            for value in [0x00, b'9', b'/', 0xff] {
                let mut bytes = good.clone();
                bytes[at] = value;
                read_all(&bytes);
            }
        }
    }

    /// Nothing but this module opens the file, so the probe and the frame
    /// index have to answer for it themselves.
    #[test]
    fn the_file_probes_and_indexes_as_a_still_of_its_own_size() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("art.AI");
        std::fs::write(&path, sample()).unwrap();
        assert!(is_ai(&path));

        let probe = crate::probe::probe(path.as_path()).unwrap();
        let video = probe.video.as_ref().unwrap();
        assert_eq!((video.width, video.height), (8, 6));
        assert!(!probe.runs_as_video());
        let index = crate::index::build_frame_index(path.as_path()).unwrap();
        assert_eq!(index.frame_count(), 1);

        assert_eq!(open(&path).unwrap().artboards[0].layers.len(), 3);
        let frame = crate::read_own(&crate::sequence::MediaSource::file(&path), 0, None).unwrap();
        assert_eq!(frame.unwrap().rgba.len(), 8 * 6 * 4);
    }
}

/// A real document, when `LUMIT_AI_SAMPLE` names one: how its layers are cut.
#[cfg(test)]
#[test]
#[ignore = "needs a document named by LUMIT_AI_SAMPLE"]
#[allow(clippy::unwrap_used, clippy::print_stdout)]
fn a_sample_document_is_cut_along_its_sublayers() {
    let path = std::env::var("LUMIT_AI_SAMPLE").unwrap();
    let doc = open_sublayers_here(Path::new(&path), true).unwrap();
    for layer in &doc.artboards[0].layers {
        println!("{} runs {:?}", layer.name, layer.blends);
        for s in &layer.sublayers {
            println!("    sub {} {} {:?}", s.name, s.visible, s.parent);
        }
        for p in &layer.pieces {
            println!("    piece {:?} {}", p.sublayer, p.blend);
        }
    }
}

/// Each piece of the document `LUMIT_AI_SAMPLE` names, drawn into the folder
/// `LUMIT_AI_OUT` names, and checked against its layer drawn whole.
#[cfg(test)]
#[test]
#[ignore = "needs a document named by LUMIT_AI_SAMPLE"]
#[allow(clippy::unwrap_used, clippy::print_stdout)]
fn a_sample_document_s_pieces_make_up_its_layers() {
    let path = std::env::var("LUMIT_AI_SAMPLE").unwrap();
    let out = std::env::var("LUMIT_AI_OUT").unwrap();
    // `LUMIT_AI_SHALLOW` cuts along the sublayers only.
    let groups = std::env::var_os("LUMIT_AI_SHALLOW").is_none();
    let run_of = if groups { piece } else { sublayer_piece };
    let doc = open_sublayers_here(Path::new(&path), groups).unwrap();
    let save = |name: &str, frame: &DecodedFrame| {
        let mut pam = format!(
            "P7\nWIDTH {}\nHEIGHT {}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n",
            frame.width, frame.height
        )
        .into_bytes();
        pam.extend_from_slice(&frame.rgba);
        std::fs::write(Path::new(&out).join(format!("{name}.pam")), pam).unwrap();
    };
    for (index, layer) in doc.artboards[0].layers.iter().enumerate() {
        let i = u32::try_from(index).unwrap();
        let whole = read_layer_here(Path::new(&path), 0, Some(i), None, Some(960)).unwrap();
        save(&format!("layer-{index}"), &whole);
        let mut sum = vec![0f32; whole.rgba.len()];
        for (p, record) in layer.pieces.iter().enumerate() {
            let run = run_of(u32::try_from(p).unwrap());
            let frame = read_layer_here(Path::new(&path), 0, Some(i), Some(run), Some(960)).unwrap();
            save(&format!("piece-{index}-{p}"), &frame);
            // The frame is the piece's box, where the import said it is.
            let [x, y, w, h] = region_of(record.bounds.unwrap(), &doc.artboards[0], (whole.width, whole.height));
            assert_eq!(
                (frame.width, frame.height),
                (w, h),
                "piece {p} of {}",
                layer.name
            );
            for (k, px) in frame.rgba.chunks_exact(4).enumerate() {
                let k = u32::try_from(k).unwrap();
                let at = ((y + k / w) * whole.width + x + k % w) as usize * 4;
                let s = &mut sum[at..at + 4];
                let a = f32::from(px[3]) / 255.0;
                for c in 0..3 {
                    s[c] = f32::from(px[c]) * a + s[c] * (1.0 - a);
                }
                s[3] = a + s[3] * (1.0 - a);
            }
        }
        if layer.pieces.is_empty() {
            continue;
        }
        let worst = whole
            .rgba
            .chunks_exact(4)
            .zip(sum.chunks_exact(4))
            .map(|(w, s)| {
                let a = f32::from(w[3]) / 255.0;
                (0..3)
                    .map(|c| (f32::from(w[c]) * a - s[c]).abs())
                    .fold((a - s[3]).abs() * 255.0, f32::max)
            })
            .enumerate()
            .fold(
                (0.0, 0),
                |(m, at), (k, d)| if d > m { (d, k) } else { (m, at) },
            );
        let (worst, at) = worst;
        let at = u32::try_from(at).unwrap();
        println!("  worst at {}, {}", at % whole.width, at / whole.width);
        let far = whole
            .rgba
            .chunks_exact(4)
            .zip(sum.chunks_exact(4))
            .filter(|(w, s)| (f32::from(w[3]) / 255.0 - s[3]).abs() > 0.1)
            .count();
        println!(
            "{}: {} pieces, worst {worst:.1}, {far} pixels off",
            layer.name,
            layer.pieces.len()
        );
    }
}

/// Each path of the document `LUMIT_AI_SAMPLE` names, as **Import as ▸
/// Shapes** reads it: how many each layer and group holds.
#[cfg(test)]
#[test]
#[ignore = "needs a document named by LUMIT_AI_SAMPLE"]
#[allow(clippy::unwrap_used, clippy::print_stdout)]
fn a_sample_document_s_paths_are_told_what_holds_them() {
    let path = std::env::var("LUMIT_AI_SAMPLE").unwrap();
    let doc = open_sublayers_here(Path::new(&path), true).unwrap();
    for (index, layer) in doc.artboards[0].layers.iter().enumerate() {
        let i = u32::try_from(index).unwrap();
        let paths = read_paths_here(Path::new(&path), 0, Some(i), Some(OBJECTS)).unwrap();
        let mut count = std::collections::BTreeMap::<Option<u32>, usize>::new();
        for p in &paths {
            *count.entry(p.owner).or_default() += 1;
        }
        let kinds = |k: AiKind| layer.sublayers.iter().filter(|s| s.kind == k).count();
        println!(
            "{}: {} paths, {} layers, {} groups, {} Live Paint; held {:?}",
            layer.name,
            paths.len(),
            kinds(AiKind::Layer),
            kinds(AiKind::Group),
            kinds(AiKind::LivePaint),
            count
                .iter()
                .map(|(o, n)| {
                    let what = o.and_then(|o| layer.sublayers.get(o as usize));
                    let name = what.map_or("-".to_owned(), |s| format!("{}{:?}", s.name, s.kind));
                    format!("{name}:{n}")
                })
                .collect::<Vec<_>>()
                .join(" ")
        );
    }
}
