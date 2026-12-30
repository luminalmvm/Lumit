use super::preview::{preset_stage, PreviewCache};
use super::BridgeError;
use crate::api::{composition::BridgeCompSettings, state::BridgeRenderedFrame};
use flutter_rust_bridge::frb;
use lumit_cache::disk::Parked;
use lumit_core::{
    anim::Property,
    model::{Document, LayerKind, LightKind, ProjectItem},
};
use lumit_render::model::{Borrowed, TurningView};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::UNIX_EPOCH;
use uuid::Uuid;

const MODEL_TURN_FRAMES: u32 = 48;
const MODEL_TURN_ACROSS: u32 = 8;
const TILE: (u32, u32) = (320, 180);
const POSTER_EDGE: u32 = 640;
const POSTER_TURN: f64 = 30.0;
const SWING: f64 = 60.0;
const STAND_UP: f64 = 90.0;
const DARK: f64 = 70.0;
const MOST_LIGHT: f64 = 8.0;
const AMBIENT: f64 = 35.0;
const PLAIN_NAMES: [&str; 4] = ["model", "scene", "source", "untitled"];
const LEAST_ZOOM: f64 = 0.5;
const MOST_ZOOM: f64 = 4.0;
const LOOK: u32 = 4;
const DEEPEST: usize = 8;
const MOST: usize = 5000;
const MOST_LOOKED_AT: usize = 200_000;

static CACHE: PreviewCache = PreviewCache::new("model-previews", 512 << 20);
static DRAWING: Mutex<()> = Mutex::new(());
static UNREADABLE: Mutex<Option<HashSet<u128>>> = Mutex::new(None);

fn hold<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn clear() {
    CACHE.clear();
}

pub struct BridgeLibraryModel {
    pub path: String,
    pub name: String,
    pub group: String,
}

pub fn library_models(folder: String) -> Vec<BridgeLibraryModel> {
    let root = PathBuf::from(folder);
    let (mut found, mut left) = (Vec::new(), MOST_LOOKED_AT);
    walk(&root, &root, 0, &mut left, &mut found);
    lift_lone(&mut found);
    found.sort_by_cached_key(|m| (m.group.to_lowercase(), m.name.to_lowercase()));
    found
}

fn walk(
    root: &Path,
    folder: &Path,
    depth: usize,
    left: &mut usize,
    found: &mut Vec<BridgeLibraryModel>,
) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        if found.len() >= MOST || *left == 0 {
            return;
        }
        *left -= 1;
        let path = entry.path();
        let hidden = entry.file_name().to_string_lossy().starts_with('.');
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if hidden {
            continue;
        }
        if kind.is_dir() {
            if depth < DEEPEST {
                walk(root, &path, depth + 1, left, found);
            }
            continue;
        }
        if !opens_here(&path) || !path.is_file() {
            continue;
        }
        let group = folder
            .strip_prefix(root)
            .map(|inside| {
                inside
                    .iter()
                    .map(|part| part.to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/")
            })
            .unwrap_or_default();
        found.push(BridgeLibraryModel {
            name: path
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_default(),
            path: path.to_string_lossy().into_owned(),
            group,
        });
    }
}

fn parent_of(group: &str) -> &str {
    group.rsplit_once('/').map_or("", |(parent, _)| parent)
}

fn lift_lone(found: &mut [BridgeLibraryModel]) {
    let mut held = HashMap::<String, usize>::new();
    for model in found.iter() {
        let mut group = model.group.as_str();
        while !group.is_empty() {
            *held.entry(group.to_owned()).or_default() += 1;
            group = parent_of(group);
        }
    }
    let plain = |name: &str| PLAIN_NAMES.contains(&name.to_lowercase().as_str());
    for model in found {
        let rename = plain(&model.name);
        while held.get(&model.group) == Some(&1) {
            let parent = parent_of(&model.group).to_owned();
            let leaf = model.group.rsplit('/').next().unwrap_or_default();
            if rename && !plain(leaf) {
                model.name = leaf.to_owned();
            }
            model.group = parent;
        }
    }
}

fn opens_here(path: &Path) -> bool {
    path.extension().is_some_and(|ext| {
        let ext = ext.to_string_lossy().to_lowercase();
        lumit_scene::EXTENSIONS.contains(&ext.as_str())
    }) && !lumit_scene::is_volume(path)
}

pub fn model_preview(path: String, turn: bool) -> Result<Option<BridgeRenderedFrame>, BridgeError> {
    let file = PathBuf::from(&path);
    let meta = std::fs::metadata(&file).map_err(|_| BridgeError::ReadFailed)?;
    let saved = meta
        .modified()
        .ok()
        .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |at| at.as_nanos());
    let name = |turn: bool| {
        PreviewCache::name(&[
            &LOOK.to_le_bytes(),
            &lumit_scene::READS_AS.to_le_bytes(),
            path.as_bytes(),
            &meta.len().to_le_bytes(),
            &saved.to_le_bytes(),
            &[u8::from(turn)],
        ])
    };
    if let Some(kept) = CACHE.load(name(turn)) {
        return Ok(Some(kept));
    }
    let failed = |add: bool| {
        let mut slot = hold(&UNREADABLE);
        let known = slot.get_or_insert_with(HashSet::new);
        if add {
            known.insert(name(false));
        }
        known.contains(&name(false))
    };
    let _one = hold(&DRAWING);
    if let Some(kept) = CACHE.load(name(turn)) {
        return Ok(Some(kept));
    }
    if failed(false) || (turn && busy()) {
        return Ok(None);
    }
    let cleared = crate::framecache::disk::clears();
    let Some(mut stage) = Stage::open(path.clone())? else {
        failed(true);
        return Ok(None);
    };
    let still = stage.poster().map(frame_of);
    let Some(picture) = (if turn { stage.sheet() } else { still }) else {
        return Ok(None);
    };
    CACHE.store(
        cleared,
        Parked {
            hash: name(turn),
            width: picture.width,
            height: picture.height,
            bytes: &picture.rgba,
            bgra: false,
            cost_ms: 1000,
            scale_q: 1000,
        },
    );
    Ok(Some(picture))
}

fn busy() -> bool {
    crate::turns::is_playing() || crate::export::export_running()
}

fn brightness(rgba: &[u8]) -> f64 {
    let (mut sum, mut seen) = (0.0, 0.0);
    for pixel in rgba.chunks_exact(4).filter(|pixel| pixel[3] > 0) {
        sum += f64::from(*pixel[..3].iter().max().unwrap_or(&0));
        seen += f64::from(pixel[3]) / 255.0;
    }
    if seen > 0.0 {
        sum / seen
    } else {
        255.0
    }
}

struct Pose {
    turn: f64,
    tip: f64,
    zoom: f64,
}

struct Stage {
    doc: Document,
    comp: Uuid,
    view: TurningView,
    light_times: f64,
    _model: Borrowed,
}

impl Stage {
    fn open(path: String) -> Result<Option<Self>, BridgeError> {
        let stage = preset_stage(None)?;
        let project = stage.handle();
        let settings = BridgeCompSettings {
            width: 1920,
            height: 1080,
            ..BridgeCompSettings::defaults()
        };
        let comp = project.new_composition(settings.name.clone(), Some(settings))?;
        let footage = project.import_footage(path)?;
        comp.add_footage_layer(&footage, None, None)?;
        let mut doc = Document::clone(
            &comp
                .project()?
                .read()
                .map_err(|_| BridgeError::ReadFailed)?
                .store
                .snapshot(),
        );
        for item in &mut doc.items {
            if let ProjectItem::Footage(footage) = item {
                footage.interpretation.read_by_lumit = true;
            }
        }
        let Some(model) = lumit_render::model::borrow(&doc, footage.id()) else {
            return Ok(None);
        };
        let view = lumit_render::model::turning_view(&model.scene.bounds, (1920.0, 1080.0));
        Ok(Some(Self {
            doc,
            comp: comp.id(),
            view,
            light_times: 1.0,
            _model: model,
        }))
    }

    fn turn_at(&self, step: u32) -> f64 {
        let part = f64::from(step) / f64::from(MODEL_TURN_FRAMES);
        if self.view.paper {
            SWING * (std::f64::consts::TAU * part + std::f64::consts::FRAC_PI_6).sin()
        } else {
            POSTER_TURN + 360.0 * part
        }
    }

    fn step(&self, step: u32, edge: u32) -> Option<(Vec<u8>, u32, u32)> {
        let turn = self.turn_at(step);
        self.picture(
            &Pose {
                turn,
                tip: 0.0,
                zoom: 1.0,
            },
            edge,
        )
    }

    fn poster(&mut self) -> Option<(Vec<u8>, u32, u32)> {
        let poster = self.step(0, POSTER_EDGE)?;
        let level = brightness(&poster.0);
        if level >= DARK {
            return Some(poster);
        }
        self.light_times = (DARK / level.max(1.0)).powf(2.2).min(MOST_LIGHT);
        self.step(0, POSTER_EDGE).or(Some(poster))
    }

    fn sheet(&self) -> Option<BridgeRenderedFrame> {
        let row = (TILE.0 * 4) as usize;
        let sheet_row = row * MODEL_TURN_ACROSS as usize;
        let down = MODEL_TURN_FRAMES.div_ceil(MODEL_TURN_ACROSS);
        let mut sheet = vec![0; sheet_row * (TILE.1 * down) as usize];
        for step in 0..MODEL_TURN_FRAMES {
            if busy() {
                return None;
            }
            let (tile, width, height) = self.step(step, TILE.0)?;
            if (width, height) != TILE {
                return None;
            }
            let left = row * (step % MODEL_TURN_ACROSS) as usize;
            let top = (TILE.1 * (step / MODEL_TURN_ACROSS)) as usize;
            for (line, pixels) in tile.chunks_exact(row).enumerate() {
                let at = (top + line) * sheet_row + left;
                sheet[at..at + row].copy_from_slice(pixels);
            }
        }
        Some(BridgeRenderedFrame {
            frame: 0,
            width: TILE.0 * MODEL_TURN_ACROSS,
            height: TILE.1 * down,
            rgba: sheet,
        })
    }

    fn picture(&self, pose: &Pose, edge: u32) -> Option<(Vec<u8>, u32, u32)> {
        let mut turned = self.doc.clone();
        let comp = turned.comp_mut(self.comp)?;
        let tipped = (pose.tip != 0.0).then(|| {
            let mut stand = lumit_core::edits::null_layer(comp);
            stand.switches.three_d = true;
            stand.transform.rotation_x = Property::fixed(pose.tip);
            stand
        });
        for layer in &mut comp.layers {
            if matches!(layer.kind, LayerKind::Model { .. }) {
                let size = Property::fixed(100.0 * f64::from(self.view.scale) * pose.zoom);
                layer.transform.scale_x = size.clone();
                layer.transform.scale_y = size.clone();
                layer.transform.scale_z = size;
                layer.transform.rotation_y = Property::fixed(pose.turn);
                if self.view.upright {
                    layer.transform.rotation_x = Property::fixed(STAND_UP);
                }
                layer.transform.orientation[0] = Property::fixed(f64::from(self.view.tilt));
                if let Some(stand) = &tipped {
                    layer.parent = Some(stand.id);
                    layer.transform.position_x = Property::fixed(0.0);
                    layer.transform.position_y = Property::fixed(0.0);
                }
            }
            if let LayerKind::Light { light } = &mut layer.kind {
                let level = match light.kind {
                    LightKind::Ambient => AMBIENT,
                    _ => 100.0,
                };
                light.intensity = Property::fixed(level * self.light_times);
                light.casts_shadows = false;
            }
        }
        comp.layers.extend(tipped);
        let alpha = crate::render::PreviewAlpha::Premultiplied;
        crate::render::preset_picture(&Arc::new(turned), self.comp, 0, edge, alpha)
    }
}

#[frb(opaque)]
pub struct ModelStand {
    stage: Mutex<Stage>,
}

impl ModelStand {
    pub fn picture(
        &self,
        turn: f64,
        tip: f64,
        zoom: f64,
        edge: u32,
    ) -> Result<Option<BridgeRenderedFrame>, BridgeError> {
        let stage = hold(&self.stage);
        let pose = Pose {
            turn: POSTER_TURN + turn,
            tip,
            zoom: zoom.clamp(LEAST_ZOOM, MOST_ZOOM),
        };
        Ok(stage.picture(&pose, edge).map(frame_of))
    }
}

pub fn open_model_stand(path: String) -> Result<Option<ModelStand>, BridgeError> {
    let Some(mut stage) = Stage::open(path)? else {
        return Ok(None);
    };
    Ok(stage.poster().map(|_| ModelStand {
        stage: Mutex::new(stage),
    }))
}

fn frame_of((rgba, width, height): (Vec<u8>, u32, u32)) -> BridgeRenderedFrame {
    BridgeRenderedFrame {
        frame: 0,
        width,
        height,
        rgba,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_lists_its_models_once_and_a_broken_one_is_read_once() {
        let dir = tempfile::tempdir().expect("a folder");
        let root = dir.path();
        for inside in ["chairs/oak", "chairs/pine", ".hidden"] {
            std::fs::create_dir_all(root.join(inside)).expect("a folder inside");
            std::fs::write(root.join(inside).join("scene.obj"), "v 0 0 0\n").expect("a model");
        }
        std::fs::write(root.join("notes.txt"), "no model").expect("a file");
        #[cfg(unix)]
        std::os::unix::fs::symlink(root, root.join("chairs/loop")).expect("a loop");
        let listed = library_models(root.to_string_lossy().into_owned());
        let seen: Vec<_> = (listed.iter())
            .map(|m| (m.group.as_str(), m.name.as_str()))
            .collect();
        assert_eq!(seen, [("chairs", "oak"), ("chairs", "pine")]);
        let gone = root.join("gone").to_string_lossy().into_owned();
        assert!(library_models(gone).is_empty());

        let broken = root.join("broken.glb");
        std::fs::write(&broken, "not a model").expect("a file");
        let known = || hold(&UNREADABLE).as_ref().map_or(0, HashSet::len);
        for _ in 0..2 {
            let path = broken.to_string_lossy().into_owned();
            assert!(model_preview(path, false).expect("no picture").is_none());
            assert_eq!(known(), 1);
        }
    }

    #[test]
    fn a_long_model_stays_in_its_tile_all_the_way_round() {
        let dir = tempfile::tempdir().expect("a folder");
        let mut wall = String::new();
        for (x, y, z) in [(-0.2, 0, -5), (-0.2, 0, 5), (-0.2, 2, 5), (-0.2, 2, -5)] {
            wall.push_str(&format!("v {x} {y} {z}\n"));
        }
        for (x, y, z) in [(0.2, 0, -5), (0.2, 0, 5), (0.2, 2, 5), (0.2, 2, -5)] {
            wall.push_str(&format!("v {x} {y} {z}\n"));
        }
        wall.push_str("f 1 2 3 4\nf 8 7 6 5\nf 5 6 2 1\nf 4 3 7 8\nf 2 6 7 3\nf 1 4 8 5\n");
        let path = dir.path().join("wall.obj");
        std::fs::write(&path, wall).expect("a model");
        let path = path.to_string_lossy().into_owned();
        let Some(sheet) = model_preview(path, true).expect("a turn") else {
            assert!(crate::render::with_ready(|_| ()).is_none());
            return;
        };
        let seen = |x: u32, y: u32| sheet.rgba[((y * sheet.width + x) * 4 + 3) as usize] > 0;
        for step in 0..MODEL_TURN_FRAMES {
            let (left, top) = (
                TILE.0 * (step % MODEL_TURN_ACROSS),
                TILE.1 * (step / MODEL_TURN_ACROSS),
            );
            assert!(
                (0..TILE.0).any(|x| seen(left + x, top + TILE.1 / 2)),
                "{step}"
            );
            assert!((0..TILE.1).all(|y| !seen(left, top + y)), "{step}");
            assert!(
                (0..TILE.1).all(|y| !seen(left + TILE.0 - 1, top + y)),
                "{step}"
            );
        }
    }
    #[test]
    fn a_model_on_its_stand_shows_from_below_and_survives_its_thumbnail() {
        let dir = tempfile::tempdir().expect("a folder");
        let path = dir.path().join("cap.obj");
        std::fs::write(
            &path,
            "v -1 0 -1\nv 1 0 -1\nv 1 0 1\nv -1 0 1\nv 0 1 0\nf 1 5 2\nf 2 5 3\nf 3 5 4\nf 4 5 1\nf 1 2 3 4\n",
        )
        .expect("a model");
        let path = path.to_string_lossy().into_owned();
        let Some(stand) = open_model_stand(path.clone()).expect("a stand") else {
            assert!(crate::render::with_ready(|_| ()).is_none());
            return;
        };
        let covered = |tip: f64, zoom: f64| {
            let picture = stand.picture(0.0, tip, zoom, 320).expect("drawn");
            let picture = picture.expect("a picture");
            picture.rgba.chunks_exact(4).filter(|p| p[3] > 127).count()
        };
        let level = covered(0.0, 1.0);
        assert!(level > 0);
        assert!(covered(0.0, 0.5) * 3 < level);
        assert_ne!(covered(80.0, 1.0), level);
        model_preview(path, false).expect("a thumbnail");
        assert_eq!(covered(0.0, 1.0), level);
    }
}
