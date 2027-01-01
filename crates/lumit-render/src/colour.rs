//! The project's OCIO config, as the renderer holds it (docs/impl/ocio.md
//! §3.2, §3.3, §5.2).
//!
//! **In plain terms.** The document stores a *name*: the path to a config file.
//! Everything else — the parsed config, the chains it resolves to, the baked
//! tables the graphics card samples — is worked out from that file and thrown
//! away freely, exactly as decoded footage is. This module is where that
//! working-out lives.
//!
//! Two things it is careful about.
//!
//! The first is the **calm degrade** (§3.3). A config that has moved or cannot
//! be read must never hold the project hostage. So a failure here is a *state*,
//! not an error: the config becomes "not usable, and here is the one sentence
//! saying why", every name the project was given is kept, and the preview
//! falls back to the built-in colour family so a frame is always produced. A
//! config that parses but asks for something Lumit does not implement is in
//! force for everything else: each space, view or look that cannot be made is
//! listed by name with its reason, and a picker greys that row out. The export
//! does the opposite and refuses — a wrong colour space in a delivered file is
//! worse than an export that did not run. That asymmetry is deliberate and is
//! the whole of the degrade rule.
//!
//! The second is that **nothing here is a second implementation**. A chain is
//! resolved by `lumit-colour`, baked by `lumit-colour`, and the baked table is
//! handed to the graphics card. The Viewer and the export bind the same table
//! to the same pass, so preview equals export because they are one dispatch
//! rather than two implementations that agree.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use lumit_colour::{
    bake::bake, bake::check_steps, bake::Artefact, bake::Shaper, bake::Stage,
    config::CONFIG_FILE_BYTES, op::Chain, op::Direction, op::Op, resolve::LoadedConfig,
    resolve::RESOLVE,
};
use lumit_core::connections::{allowed, pending_with, permits, Request};
use lumit_core::model::{Document, WorkingSpace};
use lumit_ingress::{Budget, IngressError, Limits};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Edge {
    Input(String),
    DisplayView(String, String),
    Output(String),
    Convert {
        from: String,
        to: String,
    },
    Display {
        input: String,
        display: String,
        view: String,
        inverse: bool,
    },
    Look {
        input: String,
        look: String,
        output: String,
        inverse: bool,
    },
    /// Untagged footage under a config-defined working space: the built-in
    /// sRGB decode, then Rec.709 → the working space (docs/impl/ocio.md §2.1).
    Untagged,
    /// The built-in view under a config-defined working space: the working
    /// space → Rec.709, then the sRGB encode the hardware would have done.
    BuiltinDisplay,
}

/// What one slot of a layer's parallel colour-table list is made from
/// (docs/impl/effect-registry.md §2.5a): the k-th such slot belongs to the
/// k-th `lut` or OCIO op in the stack. Strings only - no GPU work happens
/// where these are built.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum TableRequest {
    Cube(String),
    Ocio(OcioRequest),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum OcioRequest {
    Config(Edge),
    File { path: String, inverse: bool },
}

/// A refusal as the frontend needs it: the stable id it writes its own
/// translated sentence from, and the facts that fill it, by name.
///
/// The facts are the **config's own words** — a colour space, a display, a
/// look-up-table path — so they cross verbatim and are never translated, in
/// exactly the way a codec name is not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// `lumit_colour::error::ColourError::key`, or `config_unreadable` for the one
    /// refusal this module raises itself: the file the document names is not
    /// there to be parsed at all.
    pub key: String,
    pub args: Vec<(String, String)>,
}

impl Refusal {
    /// The refusal a `lumit-colour` error is, optionally noting which colour
    /// space was being resolved when it surfaced — `in_space` rather than
    /// `space`, because a refusal may already name a space of its own.
    fn from_error(e: &lumit_colour::error::ColourError, in_space: Option<&str>) -> Refusal {
        let mut args: Vec<(String, String)> = e
            .args()
            .into_iter()
            .map(|(name, value)| (name.to_string(), value))
            .collect();
        if let Some(space) = in_space {
            args.push(("in_space".to_string(), space.to_string()));
        }
        Refusal {
            key: e.key().to_string(),
            args,
        }
    }
}

/// One thing a picker names that a loaded config cannot make. The rest of the
/// config stays in force: a look nobody picked is no reason to lose every view,
/// so a refusal is per name and said where the name is offered (§3.3).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Item {
    Input(String),
    Output(String),
    View(String, String),
    Look(String),
}

pub struct Loaded {
    pub path: String,
    /// The content hash of the config file. Part of every frame's name, so
    /// editing the config on disk retires the frames it made.
    pub hash: u64,
    /// `None` when the file could not be read or parsed — the state the
    /// degrade ladder reads. What a parsed config cannot make is in `problems`.
    config: Option<LoadedConfig>,
    /// Every name the config offers that it cannot make, with the engine's
    /// sentence and the keyed refusal the frontend writes its own from.
    /// Worked out once at load, so a picker greys the row out rather than a
    /// render discovering it.
    problems: BTreeMap<Item, (String, Refusal)>,
    /// Linear Rec.709 → the working space, when the project composites in
    /// the config's `scene_linear` and the config can say what that is.
    /// `None` is Lumit's own working space, or a config that cannot say.
    rec709_to_working: Option<lumit_colour::matrix::Matrix34>,
    /// One calm sentence, present exactly when `config` is `None`.
    pub problem: Option<String>,
    /// The same refusal, keyed — present exactly when `problem` is.
    ///
    /// `problem` is the engine's English, which is a fallback and nothing more:
    /// every one of these sentences has a config's own name or a file path in
    /// the middle of it, so no whole-text lookup could ever translate one. The
    /// frontend writes its own sentence from this id and its named facts
    /// (docs/17), exactly as the After Effects import report's
    /// rows are written.
    pub refusal: Option<Refusal>,
    /// Baked artefacts by edge, worked out on first use and kept. Behind a
    /// lock because a render borrows this immutably and may want an edge it has
    /// not needed before; the lock is never held across a GPU submit.
    baked: std::sync::Mutex<BTreeMap<Edge, Option<Arc<Artefact>>>>,
}

impl Loaded {
    #[must_use]
    pub fn usable(&self) -> bool {
        self.config.is_some()
    }

    #[must_use]
    pub fn problems(&self) -> &BTreeMap<Item, (String, Refusal)> {
        &self.problems
    }

    #[must_use]
    pub fn working_space(&self) -> Option<&str> {
        self.config.as_ref()?.working_space()
    }

    #[must_use]
    pub fn rec709_to_working(&self) -> Option<&lumit_colour::matrix::Matrix34> {
        self.rec709_to_working.as_ref()
    }

    /// What the config calls itself, for the OCIO effects' Information row:
    /// its own name or description, or the file's name when it states
    /// neither. Empty when unusable.
    #[must_use]
    pub fn name(&self) -> String {
        let Some(c) = &self.config else {
            return String::new();
        };
        if !c.config.name.is_empty() {
            return c.config.name.clone();
        }
        Path::new(&self.path)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    /// The names a picker lists, in the config's own order — active spaces
    /// only, then each display with its views, then the looks. Empty when
    /// unusable.
    #[must_use]
    #[allow(clippy::type_complexity)]
    pub fn vocabulary(&self) -> (Vec<String>, Vec<(String, Vec<String>)>, Vec<String>) {
        let Some(c) = &self.config else {
            return (Vec::new(), Vec::new(), Vec::new());
        };
        let looks = c
            .config
            .look_names()
            .into_iter()
            .map(str::to_owned)
            .collect();
        let spaces = c
            .config
            .active_space_names()
            .into_iter()
            .map(str::to_owned)
            .collect();
        let active = |all: Vec<String>, listed: &[String]| {
            let kept: Vec<String> = listed
                .iter()
                .filter_map(|l| all.iter().find(|n| n.eq_ignore_ascii_case(l)).cloned())
                .collect();
            if kept.is_empty() {
                all
            } else {
                kept
            }
        };
        let all = &c.config.displays;
        let names = all.iter().map(|d| d.name.clone()).collect();
        let displays = active(names, &c.config.active_displays)
            .into_iter()
            .filter_map(|name| all.iter().find(|d| d.name == name))
            .map(|d| {
                let views = d.views.iter().map(|v| v.name.clone()).collect();
                (d.name.clone(), active(views, &c.config.active_views))
            })
            .collect();
        (spaces, displays, looks)
    }

    /// The baked table for one edge, or `None` if this config cannot make it.
    ///
    /// Resolution and baking happen once per edge and are kept: a config is
    /// immutable, so the answer cannot change while it is loaded. A refusal is
    /// cached too — asking again would refuse again, and re-resolving a chain
    /// on every frame to be told no is the kind of cost that only shows up on
    /// someone else's machine.
    pub fn artefact(&self, edge: &Edge) -> Option<Arc<Artefact>> {
        if let Ok(cache) = self.baked.lock() {
            if let Some(hit) = cache.get(edge) {
                return hit.clone();
            }
        }
        let made = self.bake_edge(edge).map(Arc::new);
        if let Ok(mut cache) = self.baked.lock() {
            cache.insert(edge.clone(), made.clone());
        }
        made
    }

    fn bake_edge(&self, edge: &Edge) -> Option<Artefact> {
        let c = self.config.as_ref()?;
        // An effect's empty name is the working space, whose shaper is the
        // default one (§5.1): the document has no name for it.
        fn named(s: &str) -> Option<&str> {
            (!s.is_empty()).then_some(s)
        }
        let shaper_of = |s: &String| named(s).map_or(Shaper::DEFAULT, |n| c.shaper_for(n));
        let (chain, shaper) = match edge {
            Edge::Input(name) => (c.from_space(name), c.shaper_for(name)),
            // The working space is the domain of both of these, and the
            // document has no name for it — so the default shaper stands, which
            // is what §5.1 says it is for.
            Edge::DisplayView(display, view) => (c.display_view(display, view), Shaper::DEFAULT),
            Edge::Output(name) => (c.to_space(name), Shaper::DEFAULT),
            Edge::Convert { from, to } => (c.convert(named(from), named(to)), shaper_of(from)),
            // Inverted, the domain is the view's display encoding, which the
            // default shaper covers. A view with a 3D table in it refuses to
            // invert, by name, and the effect passes through.
            Edge::Display {
                input,
                display,
                view,
                inverse,
            } => (
                c.display_view_from(named(input), display, view)
                    .and_then(|chain| {
                        if *inverse {
                            chain.inverted(view)
                        } else {
                            Ok(chain)
                        }
                    }),
                if *inverse {
                    Shaper::DEFAULT
                } else {
                    shaper_of(input)
                },
            ),
            Edge::Look {
                input,
                look,
                output,
                inverse,
            } => {
                let spec = if *inverse {
                    format!("-{look}")
                } else {
                    look.clone()
                };
                (
                    c.look_between(named(input), &spec, named(output)),
                    shaper_of(input),
                )
            }
            // The two built-in edges: the sRGB curve the hardware applies,
            // with the primaries change beside it. Both refuse without the
            // matrix, which is when the hardware path is the right one.
            Edge::Untagged => {
                let m = *self.rec709_to_working.as_ref()?;
                (
                    Ok(Chain::new(vec![
                        srgb_curve(Direction::Forward),
                        Op::Matrix(m),
                    ])),
                    Shaper::DEFAULT,
                )
            }
            Edge::BuiltinDisplay => {
                let m = lumit_colour::matrix::invert(self.rec709_to_working.as_ref()?).ok()?;
                (
                    Ok(Chain::new(vec![
                        Op::Matrix(m),
                        srgb_curve(Direction::Inverse),
                    ])),
                    Shaper::DEFAULT,
                )
            }
        };
        bake(&chain.ok()?, shaper).ok()
    }
}

/// The sRGB transfer curve as a chain step: forward decodes, inverse encodes.
/// The same numbers the hardware's sRGB texture formats use, so a baked
/// built-in edge and the hardware path agree (the double-encode test).
fn srgb_curve(dir: Direction) -> Op {
    Op::MonCurve {
        gamma: [2.4; 3],
        offset: [0.055; 3],
        dir,
    }
}

impl Loaded {}

#[derive(Default)]
pub struct ColourState {
    loaded: Option<Arc<Loaded>>,
    /// What `loaded` was built from, so an unchanged document costs one
    /// comparison rather than one parse.
    from: Option<(String, u64, WorkingSpace)>,
    /// The look-up-table files the loaded config names
    /// ([`LoadedConfig::files_read`]), kept so the next sync can ask whether any
    /// of them has been edited — the file list is only knowable once the config
    /// has been parsed, and editing a LUT leaves the config's own bytes alone.
    files: Vec<std::path::PathBuf>,
    waiting: Vec<String>,
}

impl ColourState {
    /// Bring the state into line with the document. Cheap and safe to call at
    /// the top of every render: it reads the config file's bytes and returns
    /// immediately if they hash to what is already loaded.
    pub fn sync(&mut self, doc: &Document) {
        let Some(media) = &doc.colour.config else {
            self.loaded = None;
            self.from = None;
            self.files.clear();
            self.waiting.clear();
            return;
        };
        let path = media.on_disk().to_owned();
        let bytes = match lumit_ingress::read_capped(Path::new(&path), CONFIG_FILE_BYTES) {
            Err(IngressError::FileTooLarge { .. }) => Some(Vec::new()),
            read => read.ok(),
        };
        // The LUT list belongs to the config already loaded, which is the only
        // list there is until this one is parsed: an edited LUT changes this
        // hash, the parse below hands back the list again, and a *changed* list
        // can only come from a changed config file, which changed the hash on
        // its own bytes.
        let working = doc.colour.working_space;
        let hash = bytes
            .as_ref()
            .map_or(0, |b| content_hash(b, self.files.as_slice(), working));
        let arrived = self.waiting.iter().any(|file| allowed(file));
        if !arrived && self.from.as_ref() == Some(&(path.clone(), hash, working)) {
            return;
        }
        let mut loaded = load(&path, hash, bytes.is_some(), working);
        self.files = loaded
            .config
            .as_ref()
            .map(LoadedConfig::files_read)
            .unwrap_or_default();
        self.waiting = loaded
            .config
            .as_ref()
            .map(LoadedConfig::files_waiting)
            .unwrap_or_default();
        // Re-fold with the list this config actually names, so the identity
        // stored is the one the next sync will compute rather than one parse
        // behind it.
        if let Some(b) = &bytes {
            loaded.hash = content_hash(b, &self.files, working);
        }
        self.from = Some((path.clone(), loaded.hash, working));
        self.loaded = Some(Arc::new(loaded));
    }

    /// The config in force, in whichever state it is. `None` means the project
    /// names none at all, which is the built-in family and today's behaviour.
    #[must_use]
    pub fn loaded(&self) -> Option<&Arc<Loaded>> {
        self.loaded.as_ref()
    }

    /// Whether a named colour space can actually be delivered right now — the
    /// question an export's refusal asks, and the one the export
    /// dialogue asks of every name it offers before it draws the row live.
    ///
    /// It is the half of the degrade rule that says no: a preview degrades to
    /// the built-in transform, a delivery does not. `false` for a config that is
    /// missing or refused, and for a name this config does not have.
    ///
    /// Answered here rather than on the renderer because the seam has no
    /// renderer in hand — the colour state is the whole of what the question
    /// needs, and one implementation is what stops the dialogue and the
    /// exporter disagreeing about the same name.
    #[must_use]
    pub fn can_deliver(&self, name: &str) -> bool {
        self.loaded
            .as_ref()
            .filter(|l| l.usable())
            .and_then(|l| l.artefact(&Edge::Output(name.to_string())))
            .is_some()
    }

    /// The config's identity for a frame's name (§5.5). Zero when there is
    /// none, so a project without a config names its frames exactly as it did
    /// before this existed, and an unusable config names them as no config at
    /// all — which it is, for rendering.
    #[must_use]
    pub fn frame_identity(&self) -> u64 {
        match &self.loaded {
            Some(l) if l.usable() => l.hash,
            _ => 0,
        }
    }
}

#[must_use]
pub fn computers_waiting(doc: &Document) -> Vec<Request> {
    let config = doc.colour.config.as_ref().and_then(|c| match c.on_disk() {
        "" => None,
        path => LoadedConfig::load(Path::new(path)).ok(),
    });
    let tables = config.map(|c| c.files_waiting()).unwrap_or_default();
    pending_with(doc, &tables)
}

#[must_use]
pub fn config_files(path: &Path) -> Vec<std::path::PathBuf> {
    LoadedConfig::load(path)
        .map(|config| config.files_read())
        .unwrap_or_default()
}

const ACROSS_NAMES: Limits = Limits {
    bytes: 64 << 30,
    items: 2_000_000,
    work: 8 << 20,
    ..RESOLVE
};

type Resolved = Result<Chain, lumit_colour::error::ColourError>;

fn load(path: &str, hash: u64, present: bool, working: WorkingSpace) -> Loaded {
    let empty = |problem: String, refusal: Refusal| Loaded {
        path: path.to_string(),
        hash,
        config: None,
        problems: BTreeMap::new(),
        rec709_to_working: None,
        problem: Some(problem),
        refusal: Some(refusal),
        baked: std::sync::Mutex::new(BTreeMap::new()),
    };
    if !present {
        return empty(
            format!(
                "the colour config {path} could not be read, so the built-in transform is in use"
            ),
            Refusal {
                key: "config_unreadable".to_string(),
                args: vec![("path".to_string(), path.to_string())],
            },
        );
    }
    let loaded = match lumit_colour::config::Config::load(Path::new(path)) {
        Ok(c) => LoadedConfig::with_working(c, working == WorkingSpace::ConfigSceneLinear),
        Err(e) => return empty(e.to_string(), Refusal::from_error(&e, None)),
    };
    // Every name a picker will offer, walked to a chain now rather than
    // discovered halfway through a render. Blender's own config names camera
    // log spaces and grading looks Lumit does not do yet, and refusing the
    // whole file for those would lose the views people actually use, so each
    // name refuses on its own and says why where it is offered.
    let mut problems = BTreeMap::new();
    let mut left = ACROSS_NAMES;
    let mut note = |item: Item, resolve: &dyn Fn(&mut Budget) -> Resolved| {
        let mut spent = Budget::new(Limits {
            bytes: RESOLVE.bytes.min(left.bytes),
            items: RESOLVE.items.min(left.items),
            work: RESOLVE.work.min(left.work),
            ..RESOLVE
        });
        let result = resolve(&mut spent).and_then(|chain| check_steps(&chain));
        left.bytes -= spent.spent_bytes();
        left.items -= spent.spent_items();
        left.work -= spent.spent_work();
        if let Err(e) = result {
            problems.insert(item, (e.to_string(), Refusal::from_error(&e, None)));
        }
    };
    let mut seen = std::collections::BTreeSet::new();
    for name in &loaded.config.space_order {
        if !seen.insert(name) {
            continue;
        }
        note(Item::Input(name.clone()), &|spent| {
            loaded.convert_within(Some(name), None, spent)
        });
        note(Item::Output(name.clone()), &|spent| {
            loaded.convert_within(None, Some(name), spent)
        });
    }
    for (display, view) in lumit_colour::resolve::all_views(&loaded.config) {
        note(
            Item::View(display.to_string(), view.name.clone()),
            &|spent| loaded.display_view_within(None, display, &view.name, spent),
        );
    }
    for name in loaded.config.look_names() {
        note(Item::Look(name.to_string()), &|spent| {
            loaded.looks_within(name, spent)
        });
    }
    // A `scene_linear` the config cannot place against Rec.709 is taken as
    // Rec.709, which is what compose-through always meant; the matrix is
    // `None` and the built-in paths stay the hardware ones.
    let rec709_to_working = loaded.rec709_to_working().ok().flatten();
    Loaded {
        path: path.to_string(),
        hash,
        config: Some(loaded),
        problems,
        rec709_to_working,
        problem: None,
        refusal: None,
        baked: std::sync::Mutex::new(BTreeMap::new()),
    }
}

fn content_hash(bytes: &[u8], files: &[std::path::PathBuf], working: WorkingSpace) -> u64 {
    let mut hasher = blake3::Hasher::new();
    hasher.update(bytes);
    // The working space is part of what the config's tables mean, so the
    // choice renames every frame as surely as an edit to the file does.
    hasher.update(&[u8::from(working == WorkingSpace::ConfigSceneLinear)]);
    for file in files {
        if !permits(file) {
            continue;
        }
        hasher.update(file.as_os_str().as_encoded_bytes());
        if let Ok(meta) = std::fs::metadata(file) {
            hasher.update(&meta.len().to_le_bytes());
            if let Ok(Ok(stamp)) = meta
                .modified()
                .map(|m| m.duration_since(std::time::UNIX_EPOCH))
            {
                hasher.update(&stamp.as_nanos().to_le_bytes());
            }
        }
    }
    let d = hasher.finalize();
    let mut k = [0u8; 8];
    k.copy_from_slice(&d.as_bytes()[..8]);
    // Zero is "no config" (see `frame_identity`), so nudge the one-in-2^64 hash
    // that lands there rather than letting it mean the wrong thing.
    u64::from_le_bytes(k) | 1
}

/// The OCIO file transform's table: the file read on its own, forward or
/// undone, and baked. `None` for a file that will not read or will not invert,
/// which the effect shows as a passthrough.
#[must_use]
pub fn file_artefact(path: &str, inverse: bool) -> Option<Artefact> {
    let chain = lumit_colour::file::load(Path::new(path)).ok()?;
    let chain = if inverse {
        chain.inverted(path).ok()?
    } else {
        chain
    };
    bake(&chain, Shaper::DEFAULT).ok()
}

/// A baked artefact as the tables the graphics card takes (`lumit-gpu` depends
/// on no other Lumit crate, so the shapes are converted rather than shared).
#[must_use]
pub fn tables(artefact: &Artefact) -> lumit_gpu::OcioTables {
    let shaper = |s: &Shaper| match *s {
        Shaper::Lg2 {
            min_log2,
            max_log2,
            offset,
        } => lumit_gpu::OcioShaper::Lg2 {
            min_log2,
            max_log2,
            offset,
        },
        Shaper::Uniform { min, max } => lumit_gpu::OcioShaper::Uniform { min, max },
    };
    match artefact {
        Artefact::ShaperCube { shaper: s, cube } => lumit_gpu::OcioTables::Cube {
            size: cube.size as u32,
            data: cube.data.clone(),
            shaper: shaper(s),
        },
        Artefact::Factorised { .. } => {
            // `bake` guarantees the fixed shape, so this cannot be `None` — but
            // an engine crate answers rather than unwraps (docs/14 §4), and the
            // identity is the honest answer to "a shape I cannot execute".
            let (pre, matrix, post) =
                artefact
                    .fixed_shape()
                    .unwrap_or((None, lumit_colour::matrix::IDENTITY, None));
            let curve_shaper = pre
                .or(post)
                .map_or(lumit_colour::bake::CURVE_SHAPER, |c| c.shaper);
            lumit_gpu::OcioTables::Curves {
                pre: pre.map(|c| c.table.data.clone()),
                // Double on the way here so compositions cancel exactly; single
                // from here on, because this is what the card multiplies and
                // the CPU sampler rounds to the same twelve numbers.
                matrix: lumit_colour::matrix::single(&matrix),
                post: post.map(|c| c.table.data.clone()),
                shaper: shaper(&curve_shaper),
            }
        }
    }
}

#[must_use]
pub fn footage_colour_space(
    doc: &Document,
    kind: &lumit_core::model::LayerKind,
    lt: f64,
) -> Option<String> {
    use lumit_core::{model::LayerKind, sequence::ClipSource};
    match kind {
        LayerKind::Footage { item } => item_colour_space(doc, *item),
        LayerKind::Sequence { clips } => {
            match lumit_core::sequence::active_clip(clips, lt)?.source {
                ClipSource::Footage(item) => item_colour_space(doc, item),
                _ => None,
            }
        }
        _ => None,
    }
}

#[must_use]
pub fn item_colour_space(doc: &Document, item: uuid::Uuid) -> Option<String> {
    match doc.item(item) {
        Some(lumit_core::model::ProjectItem::Footage(f)) if f.interpretation.preserve_rgb => {
            Some(PRESERVED.to_string())
        }
        Some(lumit_core::model::ProjectItem::Footage(f)) => f.colour_space.clone(),
        _ => None,
    }
}

/// The space a footage item with Preserve RGB on is drawn in: none at all. No
/// config can name it, so it never meets a real space, and
/// [`InputTransforms::get`] answers it with no transform, not even the one
/// untagged footage takes under a config's own working space.
pub const PRESERVED: &str = "\u{0}preserved";

/// The input transforms one frame's draws may ask for, baked and uploaded.
///
/// Built once per render rather than per draw: a comp with forty layers of one
/// camera's footage wants one table, not forty. A name with no entry — and a
/// name the loaded config does not have — simply is not here, and the realiser
/// falls back to the built-in interpretation.
#[derive(Default)]
pub struct InputTransforms {
    by_space: BTreeMap<String, lumit_gpu::OcioArtefact>,
    /// What untagged footage, and footage tagged with a name the config does
    /// not have, linearises through under a config-defined working space: the
    /// built-in sRGB decode with the primaries change behind it. `None` is the
    /// hardware decode, which is right whenever the working space is Rec.709.
    default: Option<lumit_gpu::OcioArtefact>,
}

impl InputTransforms {
    #[must_use]
    pub fn build(
        doc: &Document,
        state: &ColourState,
        ctx: &lumit_gpu::GpuContext,
        engine: &lumit_gpu::ColourEngine,
    ) -> Self {
        let mut by_space = BTreeMap::new();
        let Some(loaded) = state.loaded().filter(|l| l.usable()) else {
            return Self {
                by_space,
                default: None,
            };
        };
        let default = loaded
            .artefact(&Edge::Untagged)
            .map(|a| engine.upload_ocio(ctx, &tables(&a)));
        for item in &doc.items {
            let lumit_core::model::ProjectItem::Footage(f) = item else {
                continue;
            };
            let Some(space) = &f.colour_space else {
                continue;
            };
            if by_space.contains_key(space) {
                continue;
            }
            if let Some(a) = loaded.artefact(&Edge::Input(space.clone())) {
                by_space.insert(space.clone(), engine.upload_ocio(ctx, &tables(&a)));
            }
        }
        Self { by_space, default }
    }

    /// The input transform for a footage item's space, or for none. A name
    /// the config does not have takes the untagged path, as it always did.
    #[must_use]
    pub fn get(&self, space: Option<&str>) -> Option<&lumit_gpu::OcioArtefact> {
        if space == Some(PRESERVED) {
            return None;
        }
        space
            .and_then(|s| self.by_space.get(s))
            .or(self.default.as_ref())
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_space.is_empty() && self.default.is_none()
    }
}

#[must_use]
pub fn is_factorised(artefact: &Artefact) -> bool {
    matches!(artefact, Artefact::Factorised { .. })
}

#[must_use]
pub fn stage_count(artefact: &Artefact) -> usize {
    match artefact {
        Artefact::Factorised { stages } => stages.len(),
        Artefact::ShaperCube { .. } => 0,
    }
}

#[must_use]
pub fn stages(artefact: &Artefact) -> &[Stage] {
    match artefact {
        Artefact::Factorised { stages } => stages,
        Artefact::ShaperCube { .. } => &[],
    }
}
