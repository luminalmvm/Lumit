use super::preview::{preset_stage, PreviewCache};
use super::BridgeError;
use crate::api::{composition::BridgeCompSettings, state::BridgeRenderedFrame};
use lumit_cache::disk::Parked;
use lumit_core::{
    anim::Property,
    model::{Document, LayerKind, LightKind, ProjectItem},
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::UNIX_EPOCH;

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
const LOOK: u32 = 4;
const DEEPEST: usize = 8;
const MOST: usize = 5000;

static CACHE: PreviewCache = PreviewCache::new("model-previews", 512 << 20);
static DRAWING: Mutex<()> = Mutex::new(());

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
    let mut found = Vec::new();
    walk(&root, &root, 0, &mut found);
    lift_lone(&mut found);
    found.sort_by_cached_key(|m| (m.group.to_lowercase(), m.name.to_lowercase()));
    found
}

fn walk(root: &Path, folder: &Path, depth: usize, found: &mut Vec<BridgeLibraryModel>) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let hidden = entry.file_name().to_string_lossy().starts_with('.');
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if hidden || found.len() >= MOST {
            continue;
        }
        if kind.is_dir() {
            if depth < DEEPEST {
                walk(root, &path, depth + 1, found);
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
            path.as_bytes(),
            &meta.len().to_le_bytes(),
            &saved.to_le_bytes(),
            &[u8::from(turn)],
        ])
    };
    if let Some(kept) = CACHE.load(name(turn)) {
        return Ok(Some(kept));
    }
    let _one = DRAWING.lock().map_err(|_| BridgeError::ReadFailed)?;
    if let Some(kept) = CACHE.load(name(turn)) {
        return Ok(Some(kept));
    }
    let cleared = crate::framecache::disk::clears();
    let Some((still, round)) = draw(path.clone())? else {
        return Ok(None);
    };
    for (picture, turn) in [(&still, false), (&round, true)] {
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
    }
    Ok(Some(if turn { round } else { still }))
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

fn draw(path: String) -> Result<Option<(BridgeRenderedFrame, BridgeRenderedFrame)>, BridgeError> {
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
    let turn_at = |step: u32| {
        let part = f64::from(step) / f64::from(MODEL_TURN_FRAMES);
        if view.paper {
            SWING * (std::f64::consts::TAU * part + std::f64::consts::FRAC_PI_6).sin()
        } else {
            POSTER_TURN + 360.0 * part
        }
    };
    let picture = |step: u32, edge: u32, light_times: f64| {
        let mut turned = doc.clone();
        for layer in &mut turned.comp_mut(comp.id())?.layers {
            if matches!(layer.kind, LayerKind::Model { .. }) {
                let size = Property::fixed(100.0 * f64::from(view.scale));
                layer.transform.scale_x = size.clone();
                layer.transform.scale_y = size.clone();
                layer.transform.scale_z = size;
                layer.transform.rotation_y = Property::fixed(turn_at(step));
                if view.upright {
                    layer.transform.rotation_x = Property::fixed(STAND_UP);
                }
                layer.transform.orientation[0] = Property::fixed(f64::from(view.tilt));
            }
            if let LayerKind::Light { light } = &mut layer.kind {
                let level = match light.kind {
                    LightKind::Ambient => AMBIENT,
                    _ => 100.0,
                };
                light.intensity = Property::fixed(level * light_times);
                light.casts_shadows = false;
            }
        }
        let alpha = crate::render::PreviewAlpha::Premultiplied;
        crate::render::preset_picture(&Arc::new(turned), comp.id(), 0, edge, alpha)
    };
    let mut light_times = 1.0;
    let Some(mut poster) = picture(0, POSTER_EDGE, light_times) else {
        return Ok(None);
    };
    let level = brightness(&poster.0);
    if level < DARK {
        light_times = (DARK / level.max(1.0)).powf(2.2).min(MOST_LIGHT);
        if let Some(lit) = picture(0, POSTER_EDGE, light_times) {
            poster = lit;
        }
    }
    let (rgba, width, height) = poster;
    let still = BridgeRenderedFrame {
        frame: 0,
        width,
        height,
        rgba,
    };
    let row = (TILE.0 * 4) as usize;
    let sheet_row = row * MODEL_TURN_ACROSS as usize;
    let down = MODEL_TURN_FRAMES.div_ceil(MODEL_TURN_ACROSS);
    let mut sheet = vec![0; sheet_row * (TILE.1 * down) as usize];
    for step in 0..MODEL_TURN_FRAMES {
        let Some((tile, width, height)) = picture(step, TILE.0, light_times) else {
            return Ok(None);
        };
        if (width, height) != TILE {
            return Ok(None);
        }
        let left = row * (step % MODEL_TURN_ACROSS) as usize;
        let top = (TILE.1 * (step / MODEL_TURN_ACROSS)) as usize;
        for (line, pixels) in tile.chunks_exact(row).enumerate() {
            let at = (top + line) * sheet_row + left;
            sheet[at..at + row].copy_from_slice(pixels);
        }
    }
    let round = BridgeRenderedFrame {
        frame: 0,
        width: TILE.0 * MODEL_TURN_ACROSS,
        height: TILE.1 * down,
        rgba: sheet,
    };
    Ok(Some((still, round)))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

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
}
