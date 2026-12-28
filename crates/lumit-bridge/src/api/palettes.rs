use std::path::{Path, PathBuf};

use flutter_rust_bridge::frb;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use lumit_core::model::{LinearColour, Swatch};
use lumit_core::ops::Op;
use lumit_core::palette::{self, links, BoardRow, Palette, MAX_COLOURS};

use crate::api::composition::{colour_view_pair, CompositionReference};
use crate::api::layer::LayerReference;
use crate::api::presets::{folders_under, group_of, is_stills, same_file};
use crate::api::project::{BridgeSwatch, ProjectReference};
use crate::api::stills::{numbered, safe_name};
use crate::api::BridgeError;

const EXTENSION: &str = "lumprop";
const KIND: &str = "palettes";
const FORMAT: u32 = 1;
const LARGEST_FILE: u64 = 1 << 20;
const LONGEST_SIDE: u32 = 1280;

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgePalette {
    pub id: Uuid,
    pub name: String,
    pub colours: Vec<BridgeSwatch>,
    pub board: Vec<BridgeBoardRow>,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeBoardRow {
    pub height: f64,
    pub widths: Vec<f64>,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeColourSpot {
    pub owner: Uuid,
    pub slot: String,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeColourLink {
    pub palette: Uuid,
    pub colour: Uuid,
    pub mix_r: f32,
    pub mix_g: f32,
    pub mix_b: f32,
    pub amount: f32,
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
            board: (palette.board.iter())
                .map(|row| BridgeBoardRow {
                    height: f64::from(row.height),
                    widths: row.widths.iter().copied().map(f64::from).collect(),
                })
                .collect(),
        }
    }

    #[frb(ignore)]
    fn put_on(self, mut palette: Palette) -> Palette {
        palette.id = self.id;
        palette.name = self.name.trim().to_owned();
        let mut used = std::collections::HashSet::new();
        palette.colours = self
            .colours
            .iter()
            .take(MAX_COLOURS)
            .map(|colour| Swatch {
                id: (colour.id.filter(|id| used.insert(*id))).or_else(|| Some(Uuid::now_v7())),
                ..colour.to_model()
            })
            .collect();
        palette.board = (self.board.into_iter())
            .map(|row| BoardRow {
                height: row.height as f32,
                widths: row.widths.into_iter().map(|w| w as f32).collect(),
            })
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
            let mut ops = links::followed(&held, &palettes);
            ops.insert(0, Op::SetProjectPalettes { palettes });
            let op = if ops.len() == 1 {
                ops.remove(0)
            } else {
                Op::Batch { ops }
            };
            state.store.commit(op).map_err(BridgeError::OpError)?;
        }
        Ok(())
    }

    #[frb(sync)]
    pub fn point_links_at(&self, palette: Uuid) -> Result<bool, BridgeError> {
        let state = self.state()?;
        let state = state.write().map_err(|_| BridgeError::WriteFailed)?;
        let ops = links::pointed_at(&state.store.snapshot(), palette);
        let turned = !ops.is_empty();
        if turned {
            let op = Op::Batch { ops };
            state.store.commit(op).map_err(BridgeError::OpError)?;
        }
        Ok(turned)
    }
}

impl LayerReference {
    #[frb(sync)]
    pub fn colour_link(
        &self,
        spot: BridgeColourSpot,
    ) -> Result<Option<BridgeColourLink>, BridgeError> {
        let found = links::live(&self.item()?)
            .into_iter()
            .find(|link| link.owner == spot.owner && link.slot == spot.slot);
        Ok(found.map(|link| {
            let [mix_r, mix_g, mix_b] = link.mix;
            BridgeColourLink {
                palette: link.palette,
                colour: link.colour,
                mix_r,
                mix_g,
                mix_b,
                amount: link.amount,
            }
        }))
    }

    #[frb(sync)]
    pub fn paint_colours(
        &self,
        spots: Vec<BridgeColourSpot>,
        r: f32,
        g: f32,
        b: f32,
    ) -> Result<bool, BridgeError> {
        let before = self.item()?;
        let spots = (spots.into_iter())
            .map(|spot| (spot.owner, spot.slot))
            .collect::<Vec<_>>();
        let after = links::paint(&before, &spots, [r, g, b]);
        let ops = links::ops_between(self.comp_id, &before, &after);
        let painted = !ops.is_empty();
        if painted {
            self.commit(Op::Batch { ops })?;
        }
        Ok(painted)
    }

    #[frb(sync)]
    pub fn link_colours(
        &self,
        spots: Vec<BridgeColourSpot>,
        link: Option<BridgeColourLink>,
    ) -> Result<bool, BridgeError> {
        let before = self.item()?;
        let after = match link {
            Some(link) => {
                let wanted = (spots.into_iter())
                    .map(|spot| links::ColourLink {
                        owner: spot.owner,
                        slot: spot.slot,
                        palette: link.palette,
                        colour: link.colour,
                        mix: [link.mix_r, link.mix_g, link.mix_b],
                        amount: link.amount,
                        shown: [0.0; 3],
                    })
                    .collect();
                match links::tie(&before, wanted, &self.document()?.palettes) {
                    Some(after) => after,
                    None => return Ok(false),
                }
            }
            None => {
                let spots = (spots.into_iter())
                    .map(|spot| (spot.owner, spot.slot))
                    .collect::<Vec<_>>();
                links::untie(&before, &spots)
            }
        };
        let ops = links::ops_between(self.comp_id, &before, &after);
        if !ops.is_empty() {
            self.commit(Op::Batch { ops })?;
        }
        Ok(true)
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
        let scale = (LONGEST_SIDE as f32 / side).min(1.0);
        let view = colour_view_pair(colour_view);
        let (rgba, _, _) = crate::render::viewed_frame(&doc, self.id, frame, view, scale)
            .ok_or(BridgeError::InvalidWorkerState)?;
        Ok(present(&rgba, count))
    }
}

pub fn colours_of_picture(path: String, count: u32) -> Result<Vec<BridgeSwatch>, BridgeError> {
    #[cfg(feature = "media")]
    {
        let source = lumit_media::sequence::MediaSource::file(path);
        let rgba = crate::media::picture(&source, LONGEST_SIDE).ok_or(BridgeError::ReadFailed)?;
        Ok(present(&rgba, count))
    }
    #[cfg(not(feature = "media"))]
    {
        let _ = (path, count);
        Err(BridgeError::ReadFailed)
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
    save_in(&library()?, path, palette)
}

#[frb(ignore)]
fn save_in(
    library: &Path,
    path: Option<String>,
    palette: BridgePalette,
) -> Result<BridgeLibraryPalette, BridgeError> {
    let (held, base) = match path {
        Some(path) => {
            let path = own(library, &path)?;
            let base = read(&path)?.palette;
            (Some(path), base)
        }
        None => {
            std::fs::create_dir_all(library).map_err(|_| BridgeError::WriteFailed)?;
            (None, empty(Uuid::now_v7()))
        }
    };
    let (id, was) = (base.id, base.name.clone());
    let mut palette = palette.put_on(base);
    palette.id = id;
    let named = if held.is_none() || palette.name != was {
        let folder = held.as_deref().and_then(Path::parent).unwrap_or(library);
        Some(free_path(folder, &palette.name, held.as_deref())?)
    } else {
        None
    };
    let mut path = held
        .clone()
        .or_else(|| named.clone())
        .ok_or(BridgeError::WriteFailed)?;
    let file = PaletteFile {
        version: FORMAT,
        kind: KIND.to_owned(),
        palette,
    };
    let text = serde_json::to_string_pretty(&file).map_err(|_| BridgeError::WriteFailed)?;
    lumit_ingress::files::write_whole(&path, text.as_bytes())
        .map_err(|_| BridgeError::WriteFailed)?;
    if let Some(named) = named.filter(|named| *named != path) {
        if std::fs::rename(&path, &named).is_ok() {
            path = named;
        }
    }
    Ok(BridgeLibraryPalette {
        path: path.to_string_lossy().into_owned(),
        palette: BridgePalette::of(&file.palette),
    })
}

fn free_path(folder: &Path, name: &str, held: Option<&Path>) -> Result<PathBuf, BridgeError> {
    let at = |stem: &str| folder.join(format!("{stem}.{EXTENSION}"));
    let stem = numbered(&safe_name(name)?, |stem| {
        let path = at(stem);
        let ours = held.is_some_and(|held| same_file(held, &path));
        ours || (!path.exists() && !folder.join(format!("{stem}.jpg")).exists())
    })?;
    Ok(at(&stem))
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
        board: Vec::new(),
        extra: serde_json::Map::new(),
    }
}

fn present(rgba: &[u8], count: u32) -> Vec<BridgeSwatch> {
    palette::frame::most_present(rgba, count as usize)
        .into_iter()
        .map(|rgb| swatch(rgb.map(|v| f32::from(v) / 255.0)))
        .collect()
}

fn swatch([r, g, b]: [f32; 3]) -> BridgeSwatch {
    BridgeSwatch::of(&Swatch {
        colour: LinearColour([r, g, b, 1.0]),
        name: None,
        id: None,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_palette_change_reaches_linked_text_and_effects_in_one_undo_step() {
        let project = crate::api::state::LumitBridgeState::new_project(None).unwrap();
        let comp = project.new_composition("Scene".into(), None).unwrap();
        let text = comp.add_text_layer(None).unwrap();
        text.add_effect("fill".into()).unwrap();
        let brand = |rgb| BridgePalette {
            id: Uuid::from_u128(1),
            name: "Brand".into(),
            colours: vec![BridgeSwatch {
                id: Some(Uuid::from_u128(2)),
                ..swatch(rgb)
            }],
            board: Vec::new(),
        };
        project
            .set_project_palettes(vec![brand([1.0, 0.0, 0.0])])
            .unwrap();
        let link = |amount| BridgeColourLink {
            palette: Uuid::from_u128(1),
            colour: Uuid::from_u128(2),
            mix_r: 0.0,
            mix_g: 0.0,
            mix_b: 0.0,
            amount,
        };
        let fill = BridgeColourSpot {
            owner: text.item().unwrap().id,
            slot: "fill".into(),
        };
        let effect = BridgeColourSpot {
            owner: text.item().unwrap().effects[0].id,
            slot: "colour".into(),
        };
        assert!(text.link_colours(vec![fill], Some(link(0.0))).unwrap());
        assert!(text
            .link_colours(vec![effect.clone()], Some(link(0.5)))
            .unwrap());
        let held = || {
            let layer = text.item().unwrap();
            let lumit_core::model::LayerKind::Text { document } = &layer.kind else {
                panic!("a text layer")
            };
            (document.fill.0, layer.effects[0].params.clone())
        };
        let red = held();
        assert_eq!(red.0[..3], [1.0, 0.0, 0.0]);
        project
            .set_project_palettes(vec![brand([0.0, 1.0, 0.0])])
            .unwrap();
        let green = held();
        assert_eq!(green.0[..3], [0.0, 1.0, 0.0]);
        assert_ne!(green.1, red.1);
        project.undo().unwrap();
        assert_eq!(held(), red);
        assert!(text.colour_link(effect).unwrap().is_some());
    }

    #[test]
    fn a_palette_file_follows_its_name_and_never_takes_another_ones() {
        let dir = tempfile::tempdir().unwrap();
        let save = |path: Option<&str>, name: &str| {
            let palette = BridgePalette {
                id: Uuid::now_v7(),
                name: name.to_owned(),
                colours: Vec::new(),
                board: Vec::new(),
            };
            let kept = save_in(dir.path(), path.map(str::to_owned), palette).unwrap();
            let file = Path::new(&kept.path).file_name().unwrap();
            (file.to_string_lossy().into_owned(), kept)
        };
        let (file, first) = save(None, "Sea 00:12");
        assert_eq!(file, "Sea 00-12.lumprop");
        let (file, second) = save(None, "Sea 00:12");
        assert_eq!(file, "Sea 00-12 2.lumprop");
        let (file, second) = save(Some(&second.path), "sand");
        assert_eq!(file, "sand.lumprop");
        let (file, second) = save(Some(&second.path), "Sand");
        assert_eq!(file, "Sand.lumprop");
        let (_, again) = save(Some(&second.path), "Sea 00:12");
        assert_ne!(again.path, first.path);

        let old = dir.path().join(format!("{}.lumprop", Uuid::now_v7()));
        std::fs::rename(&first.path, &old).unwrap();
        let (_, same) = save(old.to_str(), "Sea 00:12");
        assert_eq!(Path::new(&same.path), old);
        let (file, _) = save(old.to_str(), "Sky");
        assert_eq!(file, "Sky.lumprop");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
    }
}
