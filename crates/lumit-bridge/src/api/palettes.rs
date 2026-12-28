use std::path::{Path, PathBuf};

use flutter_rust_bridge::frb;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use lumit_core::model::{LinearColour, Swatch};
use lumit_core::ops::Op;
use lumit_core::palette::{self, Palette, MAX_COLOURS};

use crate::api::composition::{colour_view_pair, CompositionReference};
use crate::api::presets::{folders_under, group_of, is_stills};
use crate::api::project::{BridgeSwatch, ProjectReference};
use crate::api::BridgeError;

const EXTENSION: &str = "lumprop";
const KIND: &str = "palettes";
const FORMAT: u32 = 1;
const LARGEST_FILE: u64 = 1 << 20;
const LONGEST_SIDE: f32 = 1280.0;

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgePalette {
    pub id: Uuid,
    pub name: String,
    pub colours: Vec<BridgeSwatch>,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeLibraryPalette {
    pub path: String,
    pub palette: BridgePalette,
}

#[frb(ignore)]
#[derive(Serialize, Deserialize)]
struct PaletteFile {
    version: u32,
    kind: String,
    #[serde(flatten)]
    palette: Palette,
}

impl BridgePalette {
    #[frb(ignore)]
    fn of(palette: &Palette) -> Self {
        Self {
            id: palette.id,
            name: palette.name.clone(),
            colours: palette.colours.iter().map(BridgeSwatch::of).collect(),
        }
    }

    #[frb(ignore)]
    fn put_on(self, mut palette: Palette) -> Palette {
        palette.id = self.id;
        palette.name = self.name.trim().to_owned();
        palette.colours = self
            .colours
            .iter()
            .take(MAX_COLOURS)
            .map(BridgeSwatch::to_model)
            .collect();
        palette
    }
}

impl ProjectReference {
    #[frb(sync)]
    pub fn project_palettes(&self) -> Result<Vec<BridgePalette>, BridgeError> {
        let state = self.state()?;
        let state = state.read().map_err(|_| BridgeError::ReadFailed)?;
        Ok(state
            .store
            .snapshot()
            .palettes
            .iter()
            .map(BridgePalette::of)
            .collect())
    }

    #[frb(sync)]
    pub fn set_project_palettes(&self, palettes: Vec<BridgePalette>) -> Result<(), BridgeError> {
        let state = self.state()?;
        let state = state.write().map_err(|_| BridgeError::WriteFailed)?;
        let held = state.store.snapshot();
        let palettes = palettes
            .into_iter()
            .map(|palette| {
                let was = held.palettes.iter().find(|p| p.id == palette.id).cloned();
                let base = was.unwrap_or_else(|| empty(palette.id));
                palette.put_on(base)
            })
            .collect::<Vec<_>>();
        if palettes != held.palettes {
            state
                .store
                .commit(Op::SetProjectPalettes { palettes })
                .map_err(BridgeError::OpError)?;
        }
        Ok(())
    }
}

impl CompositionReference {
    pub fn colours_in_use(&self, frame: u64) -> Result<Vec<BridgeSwatch>, BridgeError> {
        let doc = {
            let project = self.project()?;
            let state = project.read().map_err(|_| BridgeError::ReadFailed)?;
            state.store.snapshot()
        };
        let comp = doc.comp(self.id).ok_or(BridgeError::InvalidComp)?;
        let t = comp
            .frame_rate
            .time_of_frame(frame as i64)
            .map_err(|_| BridgeError::InvalidTime)?
            .0
            .to_f64();
        Ok(palette::of_composition(&doc, self.id, t)
            .into_iter()
            .map(swatch)
            .collect())
    }

    pub fn colours_of_frame(
        &self,
        frame: u64,
        count: u32,
        colour_view: Option<Vec<String>>,
    ) -> Result<Vec<BridgeSwatch>, BridgeError> {
        let doc = {
            let project = self.project()?;
            let state = project.read().map_err(|_| BridgeError::ReadFailed)?;
            state.store.snapshot()
        };
        let comp = doc.comp(self.id).ok_or(BridgeError::InvalidComp)?;
        let side = comp.width.max(comp.height).max(1) as f32;
        let scale = (LONGEST_SIDE / side).min(1.0);
        let view = colour_view_pair(colour_view);
        let (rgba, _, _) = crate::render::viewed_frame(&doc, self.id, frame, view, scale)
            .ok_or(BridgeError::InvalidWorkerState)?;
        Ok(palette::frame::most_present(&rgba, count as usize)
            .into_iter()
            .map(|rgb| swatch(rgb.map(|v| f32::from(v) / 255.0)))
            .collect())
    }
}

pub fn list_library_palettes() -> Result<Vec<BridgeLibraryPalette>, BridgeError> {
    let library = library()?;
    let mut found: Vec<BridgeLibraryPalette> = folders_under(&library)
        .iter()
        .filter(|folder| group_of(&library, folder).is_some_and(|group| !is_stills(&group)))
        .filter_map(|folder| std::fs::read_dir(folder).ok())
        .flat_map(|entries| entries.flatten().map(|entry| entry.path()))
        .filter_map(|path| {
            let file = read(&path).ok()?;
            Some(BridgeLibraryPalette {
                path: path.to_string_lossy().into_owned(),
                palette: BridgePalette::of(&file.palette),
            })
        })
        .collect();
    found.sort_by_cached_key(|p| (p.palette.name.to_lowercase(), p.path.clone()));
    Ok(found)
}

pub fn save_library_palette(
    path: Option<String>,
    palette: BridgePalette,
) -> Result<BridgeLibraryPalette, BridgeError> {
    if palette.name.trim().is_empty() {
        return Err(BridgeError::EmptyName);
    }
    let library = library()?;
    let (path, base) = match path {
        Some(path) => {
            let path = own(&library, &path)?;
            let base = read(&path)?.palette;
            (path, base)
        }
        None => {
            std::fs::create_dir_all(&library).map_err(|_| BridgeError::WriteFailed)?;
            let id = Uuid::now_v7();
            (library.join(format!("{id}.{EXTENSION}")), empty(id))
        }
    };
    let id = base.id;
    let mut palette = palette.put_on(base);
    palette.id = id;
    let file = PaletteFile {
        version: FORMAT,
        kind: KIND.to_owned(),
        palette,
    };
    let text = serde_json::to_string_pretty(&file).map_err(|_| BridgeError::WriteFailed)?;
    lumit_ingress::files::write_whole(&path, text.as_bytes())
        .map_err(|_| BridgeError::WriteFailed)?;
    Ok(BridgeLibraryPalette {
        path: path.to_string_lossy().into_owned(),
        palette: BridgePalette::of(&file.palette),
    })
}

pub fn delete_library_palette(path: String) -> Result<(), BridgeError> {
    let path = own(&library()?, &path)?;
    read(&path)?;
    std::fs::remove_file(path).map_err(|_| BridgeError::WriteFailed)
}

fn library() -> Result<PathBuf, BridgeError> {
    lumit_project::presets_dir().ok_or(BridgeError::WriteFailed)
}

fn own(library: &Path, path: &str) -> Result<PathBuf, BridgeError> {
    let path = PathBuf::from(path);
    let inside = std::fs::canonicalize(&path)
        .ok()
        .zip(std::fs::canonicalize(library).ok())
        .is_some_and(|(file, root)| file.starts_with(root));
    if inside {
        Ok(path)
    } else {
        Err(BridgeError::InvalidItem)
    }
}

#[frb(ignore)]
fn read(path: &Path) -> Result<PaletteFile, BridgeError> {
    let ours = path
        .extension()
        .is_some_and(|x| x.eq_ignore_ascii_case(EXTENSION));
    if !ours || std::fs::metadata(path).map_or(true, |file| file.len() > LARGEST_FILE) {
        return Err(BridgeError::InvalidItem);
    }
    let text = std::fs::read_to_string(path).map_err(|_| BridgeError::ReadFailed)?;
    let file: PaletteFile = serde_json::from_str(&text).map_err(|_| BridgeError::ReadFailed)?;
    if file.kind == KIND && file.version == FORMAT {
        Ok(file)
    } else {
        Err(BridgeError::InvalidItem)
    }
}

#[frb(ignore)]
fn empty(id: Uuid) -> Palette {
    Palette {
        id,
        name: String::new(),
        colours: Vec::new(),
        extra: serde_json::Map::new(),
    }
}

fn swatch([r, g, b]: [f32; 3]) -> BridgeSwatch {
    BridgeSwatch::of(&Swatch {
        colour: LinearColour([r, g, b, 1.0]),
        name: None,
    })
}
