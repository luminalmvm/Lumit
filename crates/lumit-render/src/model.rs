use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use lumit_core::expression::ExpressionContext;
use lumit_core::model::{
    Composition, Document, FootageItem, Layer, LayerKind, ProjectItem, ShadowMode,
};
use lumit_core::model_layer::{ModelSettings, UpAxis, CARD};
use lumit_gpu::mesh::display::ModelDisplay;
use lumit_media::sequence::MediaSource;
use lumit_scene::{blender::State, Bounds, ModelScene};
use uuid::Uuid;

pub struct ModelDraw {
    pub item: Uuid,
    pub scene: Arc<ModelScene>,
    pub(crate) casts: Option<Arc<ModelScene>>,
    /// The layer's own pixels to comp pixels, parents and all, as every 3D
    /// layer is placed. Column-major.
    pub placement: [[f32; 4]; 4],
    /// Model space (metres, Y up) to the layer's pixels: the half turn about X
    /// that takes Y up to the comp's Y down, the Up axis and the Units, or the
    /// fit. Applied before `placement`. Column-major.
    pub model_to_comp: [[f32; 4]; 4],
    /// `placement` at each shutter sample when the layer blurs, empty when
    /// it doesn't.
    pub shutter: Vec<[[f32; 4]; 4]>,
    pub shutter_scenes: Vec<Arc<ModelScene>>,
    pub poses: Vec<lumit_scene::pose::Pose>,
    pub opacity: f32,
    pub casts_shadows: ShadowMode,
    pub accepts_shadows: ShadowMode,
    pub accepts_lights: bool,
    pub holdout: bool,
    /// The materials its rows change, and when one of them is glass, what
    /// it bends, laid there each time its run of 3D layers is drawn.
    pub(crate) looks: Vec<crate::model_material::Look>,
    pub(crate) behind: Mutex<Behind>,
    /// The shadow maps it takes when it differs from every other model's:
    /// a projected model's are made without the projected models, whose
    /// shadows are in the picture already.
    pub(crate) own_maps: Mutex<Option<Option<lumit_gpu::mesh::shadow::ShadowMaps>>>,
}

impl ModelDraw {
    pub(crate) fn holds_out(&self) -> bool {
        self.holdout && display().takes_shadows()
    }
}

pub(crate) enum Behind {
    Unset,
    LeftOut,
    Bends(wgpu::Texture),
}

const KEPT_BYTES: usize = 2 << 30;

/// A file by its path, the stamp it had when it was read and the Blender
/// choices made by then, so a model saved over is read again, and so is one
/// that wanted a Blender once one is picked.
type Key = (PathBuf, u64, Option<SystemTime>, u64, bool, Vec<String>);

/// A read that failed is kept too, so a broken file isn't read every frame.
struct Kept(Option<Arc<ModelScene>>);

impl lumit_cache::ByteSized for Kept {
    fn byte_size(&self) -> usize {
        self.0.as_ref().map_or(0, |s| s.byte_size())
    }
}

static KEPT: Mutex<Option<lumit_cache::ByteLru<Key, Kept>>> = Mutex::new(None);

/// Each file's missing pictures, kept after its scene goes so its badge
/// never reads it again.
static MISSING: Mutex<Option<HashMap<Key, Vec<String>>>> = Mutex::new(None);

/// The last scene read from each file, while it lives, drawn in its place
/// while the file saved over is read again.
static LAST: Mutex<Option<HashMap<PathBuf, std::sync::Weak<ModelScene>>>> = Mutex::new(None);

static HELD: Mutex<Option<HashMap<Key, Arc<ModelScene>>>> = Mutex::new(None);

static LENT: Mutex<Option<HashMap<Uuid, Arc<ModelScene>>>> = Mutex::new(None);

static READING: Mutex<Option<HashSet<Key>>> = Mutex::new(None);
static READS: AtomicU64 = AtomicU64::new(0);
static LEFT_OUT: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// On for the Viewer's thread: a model not read yet is read beside the
    /// frame and left out of it until it lands. Export never sets it, so it
    /// waits for every model.
    static ASIDE: Cell<bool> = const { Cell::new(false) };
    static STOP: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
    static UNOPENED: Cell<bool> = const { Cell::new(false) };
    /// How the Viewer's view being drawn on this thread shows models. Export
    /// never sets it, so it draws them as they are.
    static DISPLAY: Cell<ModelDisplay> = const {
        Cell::new(ModelDisplay {
            shading: lumit_gpu::mesh::display::Shading::Final,
            faces: false,
        })
    };
}

pub fn show_models(display: ModelDisplay) {
    DISPLAY.with(|d| d.set(display));
}

pub(crate) fn display() -> ModelDisplay {
    DISPLAY.with(Cell::get)
}

/// Frame name `base` as this thread shows models: the same name for the look
/// they export with, another for any other.
pub(crate) fn named_as_shown(base: u128) -> u128 {
    let code = display().code();
    if code == 0 {
        return base;
    }
    crate::cache::folded(b"models/", base, &[code])
}

pub(crate) fn stop_reads_with(flag: Arc<AtomicBool>) {
    STOP.with(|s| *s.borrow_mut() = Some(flag));
}

/// The export's cancel this thread was handed, if any, for the voice model,
/// which runs in the same thread's mix and may take minutes.
pub(crate) fn stop_flag() -> Option<Arc<AtomicBool>> {
    STOP.with(|s| s.borrow().clone())
}

pub fn read_aside(on: bool) {
    ASIDE.with(|a| a.set(on));
}

pub fn reads() -> u64 {
    READS.load(Ordering::Relaxed)
}

pub fn left_out() -> u64 {
    LEFT_OUT.load(Ordering::Relaxed)
}

pub fn reading() -> bool {
    READING
        .lock()
        .is_ok_and(|r| r.as_ref().is_some_and(|r| !r.is_empty()))
}

pub(crate) fn account_against(ledger: &Arc<lumit_budget::Ledger>) {
    crate::extrude::account_against(ledger);
    crate::audio_tap::ranges::account_against(ledger);
    if let Ok(mut slot) = KEPT.lock() {
        slot.get_or_insert_with(|| lumit_cache::ByteLru::new(KEPT_BYTES))
            .account_against(Arc::clone(ledger), lumit_budget::Tier::Ram);
    }
}

/// The scene of model item `item`, read the first time it's asked for and
/// kept after. `None` when the file is missing or won't open.
pub fn scene(doc: &Document, item: Uuid) -> Option<Arc<ModelScene>> {
    if let Some(scene) = given(item) {
        return Some(scene);
    }
    let key = key_of(doc, item)?;
    let scene = match kept(&key) {
        Some(scene) => scene,
        None if ASIDE.with(Cell::get) => {
            LEFT_OUT.fetch_add(1, Ordering::Relaxed);
            let last = last_read(&key);
            read_beside(key);
            return last;
        }
        None => read_and_keep(key.clone()).or_else(|| last_read(&key)),
    };
    if scene.is_none() && lumit_scene::blender::state(&key.0) == Some(State::NoBlender) {
        UNOPENED.with(|u| u.set(true));
    }
    scene
}

pub(crate) fn take_unopened() -> Option<String> {
    (UNOPENED.with(Cell::take)).then(|| "an addon this project needs is not installed".into())
}

pub(crate) type Pictures<'a> = (
    &'a dyn Fn(&lumit_core::model::EffectInstance, &str) -> Option<crate::draw::DofInputDraw>,
    &'a dyn Fn(&lumit_core::model::EffectInstance, &str, f64) -> Option<crate::draw::DofInputDraw>,
);

/// Model layer `layer` as the mesh pass draws it at comp time `t_comp`,
/// `None` while its file is missing, won't open or is still being read.
pub(crate) fn draw(
    doc: &Arc<Document>,
    comp: &Composition,
    layer: &Layer,
    t_comp: f64,
    context: &Arc<ExpressionContext>,
    pictures: Pictures<'_>,
) -> Option<ModelDraw> {
    let clocks = lumit_core::group::retime::GroupClocks::new(comp);
    let own = |t: f64| clocks.comp_time(layer.id, t);
    let lt = clocks.local_time(layer, t_comp);
    let plates = crate::projection::Plates::new(comp, lt, pictures);
    let picture = |rows: &lumit_core::model::EffectInstance, row: &str| plates.fetch(rows, row);
    let mut tinted = None;
    let (item, scene, model_to_comp, mut looks) = match &layer.kind {
        LayerKind::Model { item, settings } => {
            let scene = scene(doc, *item)?;
            let to_comp = model_to_comp(
                settings,
                &scene.bounds,
                (comp.width as f32, comp.height as f32),
            );
            let looks = crate::model_material::looks(settings, &scene, lt, context, &picture);
            (*item, scene, to_comp, looks)
        }
        _ => {
            let made = crate::extrude::made(layer, lt, context, &picture)?;
            tinted = Some(made.tinted);
            let same = glam::Mat4::IDENTITY.to_cols_array_2d();
            (layer.id, made.scene, same, made.looks)
        }
    };
    let material = &layer.transform.material;
    let placed = |t: f64| {
        let context = Arc::new(ExpressionContext {
            comp_time: t,
            ..(**context).clone()
        });
        crate::placement::world_placement(comp, layer, t, context)
    };
    let dt = comp.frame_seconds();
    let offsets = match layer.switches.motion_blur {
        true => comp.motion_blur.sample_offsets(),
        false => Vec::new(),
    };
    let placement = crate::placement::world_placement(comp, layer, t_comp, Arc::clone(context));
    let mut shutter: Vec<_> = offsets
        .iter()
        .map(|off| placed(t_comp + off * dt))
        .collect();
    let mut shutter_scenes = Vec::new();
    if let Some(tinted) =
        tinted.filter(|_| !offsets.is_empty() && crate::extrude::may_change(layer, lt, context))
    {
        shutter_scenes = (offsets.iter())
            .filter_map(|off| {
                let t = own(t_comp + off * dt);
                let context = Arc::new(ExpressionContext {
                    comp_time: t,
                    ..(**context).clone()
                });
                let lt = lumit_core::time::layer_time(t, layer.start_offset.0);
                crate::extrude::scene_at(layer, lt, &context, tinted)
            })
            .collect();
        if shutter_scenes.len() != offsets.len()
            || shutter_scenes.iter().all(|s| Arc::ptr_eq(s, &scene))
        {
            shutter_scenes.clear();
        }
    }
    let settings = match &layer.kind {
        LayerKind::Model { settings, .. } => Some(settings),
        _ => None,
    };
    let pose_at = |t| crate::model_motion::pose_at(comp, layer, settings?, &scene, own(t), context);
    let frame_pose = pose_at(t_comp);
    let mut poses: Vec<_> = match frame_pose.is_some() {
        true => (offsets.iter())
            .filter_map(|off| pose_at(t_comp + off * dt))
            .collect(),
        false => Vec::new(),
    };
    let at = crate::projection::Moment {
        t_comp,
        lt,
        context,
        layer,
        placement,
    };
    let (kept, file) = match settings {
        Some(settings) => (
            &settings.materials[..],
            crate::model_material::materials_of(&scene),
        ),
        None => (
            lumit_core::extrude::kept(layer).get(1..).unwrap_or(&[]),
            std::borrow::Cow::Owned(crate::extrude::faces(layer).to_vec()),
        ),
    };
    crate::projection::aim(doc, comp, kept, &file, model_to_comp, &at, &mut looks);
    // A projection is tested against one depth, in the frame's pose, so a
    // projected model's take doesn't blur. Its placement still can.
    if looks.iter().any(|l| l.projector.is_some()) {
        poses = frame_pose.iter().cloned().collect();
        shutter_scenes.clear();
    }
    if shutter_scenes.is_empty()
        && shutter.iter().all(|s| *s == placement)
        && poses.iter().all(|p| Some(p) == frame_pose.as_ref())
    {
        shutter.clear();
    }
    if shutter.is_empty() {
        poses = frame_pose.into_iter().collect();
    }
    Some(ModelDraw {
        item,
        placement,
        model_to_comp,
        shutter,
        shutter_scenes,
        poses,
        scene,
        casts: None,
        opacity: layer
            .transform
            .opacity
            .value_at_with_context(lt, Arc::clone(context)) as f32,
        casts_shadows: material.casts_shadows,
        accepts_shadows: material.accepts_shadows,
        accepts_lights: layer.switches.accepts_lights,
        holdout: material.holdout,
        looks,
        behind: Mutex::new(Behind::Unset),
        own_maps: Mutex::new(None),
    })
}

fn card() -> Arc<ModelScene> {
    static SCENE: std::sync::OnceLock<Arc<ModelScene>> = std::sync::OnceLock::new();
    Arc::clone(SCENE.get_or_init(|| Arc::new(lumit_scene::card())))
}

fn given(item: Uuid) -> Option<Arc<ModelScene>> {
    match item == CARD {
        true => Some(card()),
        false => LENT.lock().ok()?.as_ref()?.get(&item).cloned(),
    }
}

pub(crate) fn read_so_far(doc: &Document, item: Uuid) -> Option<Option<Arc<ModelScene>>> {
    match given(item) {
        Some(scene) => Some(Some(scene)),
        None => kept(&key_of(doc, item)?),
    }
}

pub(crate) type Stamp = Option<(u64, SystemTime)>;

pub(crate) fn run_stamp(path: &Path) -> Stamp {
    MediaSource {
        path: path.into(),
        sequence_fps: lumit_scene::is_volume(path).then_some((1, 1)),
        ..MediaSource::default()
    }
    .stamp_now()
}

fn key_of(doc: &Document, item: Uuid) -> Option<Key> {
    let Some(ProjectItem::Footage(f)) = doc.item(item) else {
        return None;
    };
    key_of_file(f)
}

fn key_of_file(f: &FootageItem) -> Option<Key> {
    set_file_access();
    let path = PathBuf::from(f.media.on_disk());
    let (len, at) = MediaSource::file(&path).stamp_now()?;
    let (ours, found) = (
        f.interpretation.read_by_lumit,
        f.interpretation.found_pictures.clone(),
    );
    let choices = lumit_scene::blender::choices();
    Some((path, len, Some(at), choices, ours, found))
}

/// What reading `key` came to, `None` when it hasn't been read. A file saved
/// over with something that won't open keeps its last good scene.
fn kept(key: &Key) -> Option<Option<Arc<ModelScene>>> {
    let scene = {
        let mut slot = KEPT.lock().ok()?;
        let kept = slot.get_or_insert_with(|| lumit_cache::ByteLru::new(KEPT_BYTES));
        kept.get(key).map(|k| k.0.clone())
    };
    let scene = match scene {
        Some(scene) => scene,
        None => Some(HELD.lock().ok()?.as_ref()?.get(key)?.clone()),
    };
    Some(scene.or_else(|| last_read(key)))
}

fn last_read(key: &Key) -> Option<Arc<ModelScene>> {
    LAST.lock().ok()?.as_ref()?.get(&key.0)?.upgrade()
}

/// The scene of model item `item` once its file has been read, `None` inside
/// when it wouldn't open. `None` while it hasn't been, and a read beside
/// starts, so a panel can ask as it draws.
pub fn scene_if_read(doc: &Document, item: Uuid) -> Option<Option<Arc<ModelScene>>> {
    if let Some(scene) = given(item) {
        return Some(Some(scene));
    }
    let Some(key) = key_of(doc, item) else {
        return Some(None);
    };
    if let Some(scene) = kept(&key) {
        return Some(scene);
    }
    read_beside(key);
    None
}

pub struct Borrowed {
    item: Uuid,
    pub scene: Arc<ModelScene>,
}

impl Drop for Borrowed {
    fn drop(&mut self) {
        if let Ok(mut lent) = LENT.lock() {
            lent.get_or_insert_with(HashMap::new).remove(&self.item);
        }
    }
}

const PREVIEW_LIMITS: lumit_ingress::Limits = lumit_ingress::Limits {
    bytes: 1 << 30,
    ..lumit_ingress::Limits::MODEL
};

pub fn borrow(doc: &Document, item: Uuid) -> Option<Borrowed> {
    let key = key_of(doc, item)?;
    let scene = match kept(&key) {
        Some(scene) => scene?,
        None => {
            let stop = AtomicBool::new(false);
            Arc::new(lumit_scene::read_here(&key.0, PREVIEW_LIMITS, &stop).ok()?)
        }
    };
    (LENT.lock().ok()?)
        .get_or_insert_with(HashMap::new)
        .insert(item, Arc::clone(&scene));
    Some(Borrowed { item, scene })
}

pub struct TurningView {
    pub scale: f32,
    pub tilt: f32,
    pub upright: bool,
    pub paper: bool,
}

const LIES_FLAT: f32 = 0.2;
const PAPER_THIN: f32 = 0.01;

pub fn turning_view(bounds: &Bounds, comp: (f32, f32)) -> TurningView {
    let size = glam::Vec3::from(bounds.max) - glam::Vec3::from(bounds.min);
    let least = size.x.min(size.z);
    let upright = size.y < least * LIES_FLAT;
    let (across, tall, tilt) = if upright {
        (size.x.hypot(size.y), size.z, 0.0)
    } else {
        let across = size.x.hypot(size.z);
        let flat = 1.0 - (size.y / (across * 0.5).max(f32::EPSILON)).min(1.0);
        (across, size.y, 12.0 + 40.0 * flat)
    };
    let (sin, cos) = tilt.to_radians().sin_cos();
    let round = Bounds {
        min: [0.0; 3],
        max: [across, tall * cos + across * sin, across * cos + tall * sin],
    };
    let now = fitted(UpAxis::Y, bounds, comp).unwrap_or(ModelSettings::default().units as f32);
    let scale = fitted(UpAxis::Y, &round, comp).map_or(1.0, |round| round / now);
    TurningView {
        scale,
        tilt,
        upright,
        paper: size.y < least * PAPER_THIN,
    }
}

/// The eight corners of the box model item `item` fills in its layer's
/// pixels, as `settings` place it in a comp `comp` pixels in size, numbered
/// by the bits of x, y and z. `None` until its file has been read, which this
/// never does, so the Viewer can ask while it draws.
pub fn layer_box(
    doc: &Document,
    item: Uuid,
    settings: &ModelSettings,
    comp: (f32, f32),
    pose: Option<&lumit_scene::pose::Pose>,
) -> Option<[[f32; 3]; 8]> {
    let rest = read_so_far(doc, item)??.bounds;
    let bounds = pose.map_or(rest, |p| p.bounds);
    // Placed by its box at rest, so a model doesn't drift as it moves.
    let m = glam::Mat4::from_cols_array_2d(&model_to_comp(settings, &rest, comp));
    Some(std::array::from_fn(|i| {
        let corner = std::array::from_fn(|k| match i >> k & 1 {
            0 => bounds.min[k],
            _ => bounds.max[k],
        });
        m.transform_point3(glam::Vec3::from(corner)).to_array()
    }))
}

pub fn missing(doc: &Document, item: Uuid) -> Vec<String> {
    let known = key_of(doc, item).and_then(|key| MISSING.lock().ok()?.as_ref()?.get(&key).cloned());
    let mut names =
        known.unwrap_or_else(|| scene(doc, item).map_or_else(Vec::new, |s| s.missing.clone()));
    let read = key_of(doc, item).and_then(|key| kept(&key)).flatten();
    if read.is_some_and(|s| lumit_gpu::mesh::deform::left_at_rest(&s)) {
        names.push(TOO_LARGE_TO_MOVE.to_owned());
    }
    names
}

pub fn can_find_pictures(doc: &Document, item: Uuid) -> bool {
    let Some(ProjectItem::Footage(f)) = doc.item(item) else {
        return false;
    };
    let lacks = || {
        scene_if_read(doc, item)
            .flatten()
            .is_some_and(|s| s.lacks_pictures())
    };
    lumit_scene::takes_pictures(Path::new(f.media.on_disk()))
        && (!f.interpretation.found_pictures.is_empty() || lacks())
}

pub fn with_found_pictures(
    doc: &Document,
    item: Uuid,
    found: Vec<String>,
) -> Option<Vec<lumit_core::ops::Op>> {
    let Some(ProjectItem::Footage(f)) = doc.item(item) else {
        return None;
    };
    let mut next = f.clone();
    next.interpretation.found_pictures = found;
    let was = scene(doc, item)?;
    let key = key_of_file(&next)?;
    let now = match kept(&key) {
        Some(scene) => scene?,
        None => read_and_keep(key)?,
    };
    let mut ops = vec![lumit_core::ops::Op::SetFootageInterpretation {
        id: item,
        interpretation: Box::new(next.interpretation),
    }];
    ops.extend(crate::model_material::follow_file(doc, item, &was, &now));
    Some(ops)
}

pub const TOO_LARGE_TO_MOVE: &str = "Skins and morph targets, too large for this graphics card";

pub fn known_still(doc: &Document, item: Uuid) -> bool {
    key_of(doc, item)
        .and_then(|key| kept(&key))
        .flatten()
        .is_some_and(|scene| scene.clips.is_empty())
}

pub fn read_by_lumit(doc: &Document, item: Uuid) -> Option<bool> {
    let Some(key) = key_of(doc, item) else {
        return Some(false);
    };
    if key.4 || !lumit_scene::opens_either_way(&key.0) {
        return Some(key.4);
    }
    if let Some(scene) = kept(&key) {
        return Some(scene.is_some_and(|s| s.ours));
    }
    if lumit_scene::blender::converted(&key.0, &converted_dir()) {
        return Some(false);
    }
    read_beside(key);
    None
}

pub fn needs_addon(doc: &Document, item: Uuid) -> bool {
    matches!(doc.item(item), Some(ProjectItem::Footage(f))
        if lumit_scene::blender::needs_addon(Path::new(f.media.on_disk()), &converted_dir()))
}

fn converted_dir() -> PathBuf {
    lumit_project::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("models")
}

/// How far along the ray from `origin` by `direction`, in its layer's pixels,
/// model item `item` placed by `settings` in a comp `comp` pixels in size is
/// first met as `pose` has it, in parts of `direction`, and which node's part
/// it met. `None` where it misses and before the file has been read, which
/// this never does.
pub fn hit(
    doc: &Document,
    item: Uuid,
    settings: &ModelSettings,
    comp: (f32, f32),
    pose: Option<&lumit_scene::pose::Pose>,
    origin: [f32; 3],
    direction: [f32; 3],
) -> Option<(f32, usize)> {
    let scene = read_so_far(doc, item)??;
    let placed = glam::Mat4::from_cols_array_2d(&model_to_comp(settings, &scene.bounds, comp));
    scene_hit(&scene, placed, pose, origin, direction)
}

/// How far along the ray from `origin` by `direction` `scene` placed by
/// `placed` is first met as `pose` has it, in parts of `direction`, and which
/// node's part it met.
pub fn scene_hit(
    scene: &ModelScene,
    placed: glam::Mat4,
    pose: Option<&lumit_scene::pose::Pose>,
    origin: [f32; 3],
    direction: [f32; 3],
) -> Option<(f32, usize)> {
    use glam::{Mat4, Vec3};
    let (origin, direction) = (Vec3::from(origin), Vec3::from(direction));
    let mut nearest = None::<(f32, usize)>;
    for (k, node) in scene.nodes.iter().enumerate() {
        let Some(mesh) = node.mesh.and_then(|m| scene.meshes.get(m)) else {
            continue;
        };
        if pose.is_some_and(|p| p.hidden.get(k).copied().unwrap_or(false)) {
            continue;
        }
        // A pose gives vertices in model space, and with none they're in the
        // node's own, so the ray goes there.
        let world = match pose {
            Some(_) => Mat4::IDENTITY,
            None => scene.node_world(k),
        };
        let mover = pose.map(|p| p.mover(scene, k));
        let back = (placed * world).inverse();
        let (o, d) = (
            back.transform_point3(origin),
            back.transform_vector3(direction),
        );
        let whole = pose.map_or(world, |p| p.worlds.get(k).copied().unwrap_or(world));
        let mirrored = (placed * whole).determinant() < 0.0;
        for p in &mesh.primitives {
            let m = p.material.and_then(|m| scene.materials.get(m));
            let gone = m.is_some_and(|m| match m.alpha_mode {
                lumit_scene::AlphaMode::Mask => m.base_colour[3] < m.alpha_cutoff,
                lumit_scene::AlphaMode::Blend => m.base_colour[3] <= 0.0,
                lumit_scene::AlphaMode::Opaque => false,
            });
            if gone {
                continue;
            }
            // glTF's default is one-sided.
            let culled = !mirrored && !m.is_some_and(|m| m.double_sided);
            let corner = |i: u32| match &mover {
                Some(mover) => mover.vertex(p, i as usize),
                None => p.positions.get(i as usize).copied().map(Vec3::from),
            };
            let count = if p.indices.is_empty() {
                p.positions.len()
            } else {
                p.indices.len()
            };
            let index = |i: usize| p.indices.get(i).copied().unwrap_or(i as u32);
            // On a skin the part met is the bone that moves what was met most.
            let bone = |i: u32| {
                let skin = scene.skins.get(node.skin?)?;
                let (joints, shares) = (p.joints.get(i as usize)?, p.weights.get(i as usize)?);
                let most = (0..4).max_by(|&a, &b| shares[a].total_cmp(&shares[b]))?;
                skin.joints.get(usize::from(joints[most])).copied()
            };
            for t in 0..count / 3 {
                let (Some(a), Some(b), Some(c)) = (
                    corner(index(t * 3)),
                    corner(index(t * 3 + 1)),
                    corner(index(t * 3 + 2)),
                ) else {
                    continue;
                };
                // Moller and Trumbore's test.
                let (e1, e2) = (b - a, c - a);
                let q = d.cross(e2);
                let det = e1.dot(q);
                // Seen from behind when the ray runs with the face's normal.
                if !det.is_normal() || (culled && det < 0.0) {
                    continue;
                }
                let s = o - a;
                let u = s.dot(q) / det;
                let r = s.cross(e1);
                let v = d.dot(r) / det;
                let along = e2.dot(r) / det;
                let inside = u >= 0.0 && v >= 0.0 && u + v <= 1.0 && along > 0.0;
                if inside && nearest.is_none_or(|(n, _)| along < n) {
                    nearest = Some((along, bone(index(t * 3)).unwrap_or(k)));
                }
            }
        }
    }
    nearest
}

pub fn set_file_access() {
    use lumit_core::connections::permits;
    lumit_scene::set_file_access(permits, lumit_project::conversions::allowed);
}

fn read_and_keep(key: Key) -> Option<Arc<ModelScene>> {
    let stop = STOP.with(|s| s.borrow().clone()).unwrap_or_default();
    let cache = converted_dir();
    let limits = lumit_ingress::Limits::MODEL;
    let plain = || lumit_scene::read(&key.0, key.4, limits, &cache, &stop);
    let read = match lumit_scene::takes_pictures(&key.0) && !key.5.is_empty() {
        false => plain(),
        true => match lumit_scene::read_with_pictures(&key.0, &key.5, limits, &stop) {
            Err(lumit_scene::SceneError::Cancelled) => return None,
            Err(_) => plain(),
            read => read,
        },
    };
    // A read stopped part way says nothing about the file, so it isn't kept.
    if matches!(read, Err(lumit_scene::SceneError::Cancelled)) {
        return None;
    }
    let scene = read.ok().map(Arc::new);
    if let (Some(s), Ok(mut m)) = (&scene, MISSING.lock()) {
        m.get_or_insert_with(HashMap::new)
            .insert(key.clone(), s.missing.clone());
    }
    let mut slot = KEPT.lock().ok()?;
    let kept = slot.get_or_insert_with(|| lumit_cache::ByteLru::new(KEPT_BYTES));
    if kept
        .pressure()
        .is_some_and(lumit_budget::Pressure::should_trim)
    {
        kept.evict_cold_half();
    }
    if let (Some(s), Ok(mut last)) = (&scene, LAST.lock()) {
        last.get_or_insert_with(HashMap::new)
            .insert(key.0.clone(), Arc::downgrade(s));
    }
    let taken = kept.insert(key.clone(), Kept(scene.clone()));
    if let Ok(mut held) = HELD.lock() {
        let held = held.get_or_insert_with(HashMap::new);
        held.retain(|k, _| k.0 != key.0);
        if let (Some(s), false) = (&scene, taken) {
            held.insert(key, Arc::clone(s));
        }
    }
    scene
}

/// Read `key` on its own thread, once however many frames ask.
fn read_beside(key: Key) {
    let started = READING
        .lock()
        .is_ok_and(|mut r| r.get_or_insert_with(HashSet::new).insert(key.clone()));
    if !started {
        return;
    }
    READS.fetch_add(1, Ordering::Relaxed);
    let done = move |key: &Key| {
        if let Ok(mut r) = READING.lock() {
            r.get_or_insert_with(HashSet::new).remove(key);
        }
        READS.fetch_add(1, Ordering::Relaxed);
    };
    let spawned = std::thread::Builder::new()
        .name("lumit-model-read".into())
        .spawn({
            let key = key.clone();
            move || {
                read_and_keep(key.clone());
                done(&key);
            }
        });
    if spawned.is_err() {
        done(&key);
    }
}

/// Model space to the layer's pixels, for a model whose box at rest is
/// `bounds`, in a comp `comp` pixels in size. Column-major.
pub fn model_to_comp(settings: &ModelSettings, bounds: &Bounds, comp: (f32, f32)) -> [[f32; 4]; 4] {
    use glam::{Mat4, Vec3};
    // The comp is Y down, the model Y up: half a turn about X turns it over
    // and keeps it facing the camera.
    let flip = Mat4::from_rotation_x(std::f32::consts::PI);
    let (lo, hi) = (Vec3::from(bounds.min), Vec3::from(bounds.max));
    let (scale, centre) = match fitted(settings.up_axis, bounds, comp).filter(|_| settings.fit) {
        Some(scale) => (scale, (lo + hi) / 2.0),
        None => (settings.units as f32, Vec3::ZERO),
    };
    (flip
        * Mat4::from_scale(Vec3::splat(scale))
        * up_turn(settings.up_axis)
        * Mat4::from_translation(-centre))
    .to_cols_array_2d()
}

pub(crate) fn up_right(up: UpAxis) -> glam::Quat {
    let flip = glam::Mat4::from_rotation_x(std::f32::consts::PI);
    glam::Quat::from_mat4(&(flip * up_turn(up)))
}

fn up_turn(up: UpAxis) -> glam::Mat4 {
    match up {
        UpAxis::Y => glam::Mat4::IDENTITY,
        UpAxis::Z => glam::Mat4::from_rotation_x(-std::f32::consts::FRAC_PI_2),
    }
}

/// The comp pixels a metre Fit to comp gives a model whose box is `bounds`:
/// as the default camera sees it, so the near face fits too, with a little
/// room round it. `None` for a box with no width or height.
fn fitted(up: UpAxis, bounds: &Bounds, comp: (f32, f32)) -> Option<f32> {
    let size = up_turn(up)
        .transform_vector3(glam::Vec3::from(bounds.max) - glam::Vec3::from(bounds.min))
        .abs();
    let z = lumit_core::camera::default_zoom(f64::from(comp.0)) as f32;
    let fit = |c: f32, across: f32| c * z / (across * z + c * size.z / 2.0);
    (size.x > 0.0 && size.y > 0.0).then(|| fit(comp.0, size.x).min(fit(comp.1, size.y)) * 0.9)
}

pub fn size_in_comp(
    file: &FootageItem,
    settings: &ModelSettings,
    comp: (f32, f32),
) -> Option<(f32, f32)> {
    const QUICK: lumit_ingress::Limits = lumit_ingress::Limits {
        bytes: 1 << 30,
        ..lumit_ingress::Limits::MODEL
    };
    let key = key_of_file(file)?;
    let bounds = match kept(&key) {
        Some(read) => read?.bounds,
        None => (lumit_scene::read_here(&key.0, QUICK, &AtomicBool::new(false)).ok()?).bounds,
    };
    let to_comp = glam::Mat4::from_cols_array_2d(&model_to_comp(settings, &bounds, comp));
    let size = to_comp
        .transform_vector3(glam::Vec3::from(bounds.max) - glam::Vec3::from(bounds.min))
        .abs();
    let z = lumit_core::camera::default_zoom(f64::from(comp.0)) as f32;
    let nearer = z / (z - size.z / 2.0).max(1.0);
    let size = size.truncate() * nearer;
    (size.is_finite() && size.min_element() > 0.0).then_some((size.x, size.y))
}

pub fn fitted_units(doc: &Document, item: Uuid, up: UpAxis, comp: (f32, f32)) -> Option<f32> {
    fitted(up, &read_so_far(doc, item)??.bounds, comp)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_new_renderer_keeps_the_models_already_read() {
        let key: Key = (
            PathBuf::from("a model no other test reads.glb"),
            1,
            None,
            lumit_scene::blender::choices(),
            false,
            Vec::new(),
        );
        KEPT.lock()
            .unwrap()
            .get_or_insert_with(|| lumit_cache::ByteLru::new(KEPT_BYTES))
            .insert(key.clone(), Kept(Some(card())));
        account_against(&lumit_budget::Ledger::with_budgets(1 << 30, 1 << 30));
        assert!(kept(&key).flatten().is_some());
    }

    #[test]
    fn a_frame_is_named_by_what_read_its_model() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("wall.stl");
        std::fs::write(&path, b"solid wall").unwrap();
        let item = Uuid::now_v7();
        let mut footage = lumit_core::model::FootageItem {
            sequence: None,
            id: item,
            name: "wall.stl".into(),
            media: lumit_core::model::MediaRef {
                relative_path: "wall.stl".into(),
                absolute_path: path.to_string_lossy().into_owned(),
                fingerprint: None,
                extra: serde_json::Map::new(),
            },
            extra: serde_json::Map::new(),
            colour_space: None,
            source_layer: None,
            interpretation: Default::default(),
        };
        let name = |footage: &lumit_core::model::FootageItem| {
            let mut doc = Document::new();
            doc.items.push(ProjectItem::Footage(footage.clone()));
            let probes = crate::source::NoProbes;
            let stamper = crate::cache::Stamper::new(&doc, &probes, Default::default());
            lumit_eval::SourceStamper::stamp(&stamper, item, 0.0, true).map(|s| s.0)
        };
        let mut doc = Document::new();
        doc.items.push(ProjectItem::Footage(footage.clone()));
        let key = key_of(&doc, item).unwrap();
        let mut reading = READING.lock().unwrap();
        reading.get_or_insert_with(HashSet::new).insert(key.clone());
        drop(reading);
        assert_eq!(name(&footage), None, "not read yet");
        for ours in [true, false] {
            let scene = ModelScene {
                ours,
                ..ModelScene::default()
            };
            KEPT.lock()
                .unwrap()
                .get_or_insert_with(|| lumit_cache::ByteLru::new(KEPT_BYTES))
                .insert(key.clone(), Kept(Some(Arc::new(scene))));
            assert_eq!(name(&footage).unwrap().contains("#ours"), ours);
        }
        footage.interpretation.read_by_lumit = true;
        assert!(
            name(&footage).unwrap().contains("#ours"),
            "new to a project"
        );
    }
}
