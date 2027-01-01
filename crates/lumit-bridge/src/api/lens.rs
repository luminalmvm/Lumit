//! The lens window's side of the bridge, shared by Lens flare and Depth of
//! field pro: the bundled lenses, the user's own folder of them, reading and saving
//! `.lens` files, the outline the window draws, and the lens an effect keeps.

use flutter_rust_bridge::frb;
use lumit_core::fx::lens::{self, LensRow, LensRows};
use lumit_core::fx::lens_library::LENS_LIBRARY;

use crate::api::effect::{BridgeEffectValue, BridgeParamValue, BridgeScalar};
use crate::api::layer::{BridgeCameraSettings, LayerReference};
use crate::api::{effect::BridgeEffectInstance, BridgeError};

/// One surface, as the file has it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BridgeLensRow {
    /// 0 for flat.
    pub radius_mm: f32,
    pub thickness_mm: f32,
    pub ior: f32,
    pub abbe: f32,
    pub semi_ap_mm: f32,
    pub coating: f32,
    pub stop: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BridgeLens {
    pub name: String,
    pub focal_mm: f32,
    pub rows: Vec<BridgeLensRow>,
}

/// A lens in the user's folder.
#[derive(Debug, Clone)]
pub struct BridgeLensFile {
    pub name: String,
    pub path: String,
}

/// One surface's outline for the cross-section: `points` are (z, y) pairs in
/// mm, front vertex at z 0, y up. `glass_after` says the space up to the next
/// surface is glass.
#[derive(Debug, Clone)]
pub struct BridgeLensLine {
    pub points: Vec<f32>,
    pub glass_after: bool,
    pub stop: bool,
}

impl From<LensRows> for BridgeLens {
    fn from(l: LensRows) -> Self {
        Self {
            name: l.name,
            focal_mm: l.focal_mm,
            rows: l
                .rows
                .into_iter()
                .map(|r| BridgeLensRow {
                    radius_mm: r.radius_mm,
                    thickness_mm: r.thickness_mm,
                    ior: r.ior,
                    abbe: r.abbe,
                    semi_ap_mm: r.semi_ap_mm,
                    coating: r.coating,
                    stop: r.stop,
                })
                .collect(),
        }
    }
}

fn rows_of(l: &BridgeLens) -> LensRows {
    LensRows {
        name: l.name.clone(),
        focal_mm: l.focal_mm,
        rows: l
            .rows
            .iter()
            .map(|r| LensRow {
                radius_mm: r.radius_mm,
                thickness_mm: r.thickness_mm,
                ior: r.ior,
                abbe: r.abbe,
                semi_ap_mm: r.semi_ap_mm,
                coating: r.coating,
                stop: r.stop,
            })
            .collect(),
    }
}

/// A file's lens, named for the library entry or the file if it has no name.
fn parsed(text: &str, fallback: &str) -> Option<BridgeLens> {
    let mut l: BridgeLens = lens::rows(text)?.into();
    if l.name.trim().is_empty() {
        fallback.clone_into(&mut l.name);
    }
    Some(l)
}

/// The bundled lenses' names, in the Lens row's order.
#[frb(sync)]
pub fn library_lens_names() -> Vec<String> {
    LENS_LIBRARY.iter().map(|l| l.name.to_owned()).collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct BridgeLensOption {
    pub model: u32,
    pub name: String,
}

#[frb(sync)]
pub fn camera_lens_options() -> Vec<BridgeLensOption> {
    let base = lumit_core::fx::optics::profile::TABLE_BASE;
    let library = (0..).zip(LENS_LIBRARY.iter().map(|l| l.name.to_owned()));
    let presets = (base..).zip(
        lumit_core::fx::optics::profile::presets()
            .iter()
            .map(|p| p.name.clone()),
    );
    library
        .chain(presets)
        .map(|(model, name)| BridgeLensOption { model, name })
        .collect()
}

/// A bundled lens, by its Lens row index.
#[frb(sync)]
pub fn library_lens(index: u32) -> Option<BridgeLens> {
    let entry = LENS_LIBRARY.get(index as usize)?;
    parsed(entry.text, entry.name).map(|mut l| {
        entry.name.clone_into(&mut l.name);
        l
    })
}

/// The lenses in the user's folder, by name.
#[frb(sync)]
pub fn user_lenses() -> Vec<BridgeLensFile> {
    let Some(dir) = lumit_project::lenses_dir() else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<BridgeLensFile> = entries
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            if !path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("lens"))
            {
                return None;
            }
            let stem = path.file_stem()?.to_string_lossy().into_owned();
            let lens = parsed(&std::fs::read_to_string(&path).ok()?, &stem)?;
            Some(BridgeLensFile {
                name: lens.name,
                path: path.to_string_lossy().into_owned(),
            })
        })
        .collect();
    out.sort_by_key(|f| f.name.to_lowercase());
    out
}

/// Read a `.lens` file anywhere on disk.
///
/// # Errors
/// [`BridgeError::ReadFailed`] when the file cannot be read or is not a lens.
pub fn read_lens(path: String) -> Result<BridgeLens, BridgeError> {
    let text = std::fs::read_to_string(&path).map_err(|_| BridgeError::ReadFailed)?;
    let stem = std::path::Path::new(&path)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    parsed(&text, &stem).ok_or(BridgeError::ReadFailed)
}

/// Save a lens into the user's folder and answer its path. With `path` set to
/// a file already in the folder, that file is replaced; otherwise a new file is
/// made, numbered if the name is taken. Bundled lenses are built in, so nothing
/// here can change them.
///
/// # Errors
/// [`BridgeError::EmptyName`] for a blank name, [`BridgeError::ReadFailed`]
/// for a lens [`lens::rows`] would not read back, and
/// [`BridgeError::WriteFailed`] when the folder cannot be written.
pub fn save_user_lens(lens: BridgeLens, path: Option<String>) -> Result<String, BridgeError> {
    let name = lens.name.trim();
    if name.is_empty() {
        return Err(BridgeError::EmptyName);
    }
    let text = lens::write(&rows_of(&lens));
    if lens::rows(&text).is_none() {
        return Err(BridgeError::ReadFailed);
    }
    let dir = lumit_project::lenses_dir().ok_or(BridgeError::WriteFailed)?;
    std::fs::create_dir_all(&dir).map_err(|_| BridgeError::WriteFailed)?;
    let target = match path.map(std::path::PathBuf::from) {
        Some(p) if p.parent() == Some(dir.as_path()) => p,
        _ => {
            let stem: String = name
                .chars()
                .map(|c| {
                    if c.is_alphanumeric() || " -_.()".contains(c) {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            let mut p = dir.join(format!("{stem}.lens"));
            let mut n = 2;
            while p.exists() {
                p = dir.join(format!("{stem} {n}.lens"));
                n += 1;
            }
            p
        }
    };
    let part = target.with_extension("part");
    std::fs::write(&part, text)
        .and_then(|()| std::fs::rename(&part, &target))
        .map_err(|_| BridgeError::WriteFailed)?;
    Ok(target.to_string_lossy().into_owned())
}

/// The cross-section's outlines, front to back.
#[frb(sync)]
pub fn lens_drawing(lens: BridgeLens) -> Vec<BridgeLensLine> {
    const STEPS: usize = 24;
    let mut z = 0.0_f32;
    lens.rows
        .iter()
        .map(|r| {
            let mut points = Vec::with_capacity((STEPS + 1) * 2);
            for i in 0..=STEPS {
                // The column is the clear diameter, whatever the file calls it.
                let y = 0.5 * r.semi_ap_mm * (i as f32 / STEPS as f32 * 2.0 - 1.0);
                // The sphere's sag at height y; flat when it has no radius or
                // the semi-aperture outruns it.
                let sag = if r.radius_mm.abs() > 1e-6 && y.abs() < r.radius_mm.abs() {
                    r.radius_mm - r.radius_mm.signum() * (r.radius_mm * r.radius_mm - y * y).sqrt()
                } else {
                    0.0
                };
                points.push(z + sag);
                points.push(y);
            }
            let line = BridgeLensLine {
                points,
                glass_after: r.ior > 1.0001,
                stop: r.stop,
            };
            z += r.thickness_mm;
            line
        })
        .collect()
}

/// One ray of the drawing: (z, y) pairs in mm, as [`BridgeLensLine`] has them.
#[derive(Debug, Clone)]
pub struct BridgeLensRay {
    pub points: Vec<f32>,
    /// An element edge or the iris stopped it.
    pub clipped: bool,
}

#[derive(Debug, Clone)]
pub struct BridgeLensRays {
    pub rays: Vec<BridgeLensRay>,
    pub sensor_z_mm: f32,
    /// The iris's radius at this f-stop, and wide open, mm.
    pub stop_r_mm: f32,
    pub stop_full_mm: f32,
    /// The widest the lens opens.
    pub native_fstop: f32,
}

/// Parallel rays through the lens at `field_deg` off the axis, at `fstop`.
/// `None` for a lens with no stop.
#[frb(sync)]
pub fn lens_rays(lens: BridgeLens, fstop: f32, field_deg: f32) -> Option<BridgeLensRays> {
    let fan =
        lumit_core::fx::lens_fan::ray_fan(&lens::write(&rows_of(&lens)), fstop, field_deg, 21)?;
    Some(BridgeLensRays {
        rays: fan
            .rays
            .into_iter()
            .map(|r| BridgeLensRay {
                points: r.points.into_iter().flatten().collect(),
                clipped: r.clipped,
            })
            .collect(),
        sensor_z_mm: fan.sensor_z_mm,
        stop_r_mm: fan.stop_r_mm,
        stop_full_mm: fan.stop_full_mm,
        native_fstop: fan.native_fstop,
    })
}

impl BridgeEffectInstance {
    /// The lens this effect keeps, which wins over its Lens row.
    #[frb(sync)]
    pub fn kept_lens(&self) -> Option<BridgeLens> {
        let (name, text) = lens::embedded(&self.effect)?;
        parsed(text, name)
    }

    /// Keep `lens` in the effect, or `None` to go back to the Lens row. Staged
    /// like `set_value`; `LayerReference::set_effects` commits it.
    #[frb(sync)]
    pub fn set_kept_lens(&mut self, lens: Option<BridgeLens>) {
        match lens {
            Some(l) => {
                let text = lens::write(&rows_of(&l));
                lens::set_embedded(&mut self.effect, Some((&l.name, &text)));
            }
            None => lens::set_embedded(&mut self.effect, None),
        }
    }
}

impl BridgeCameraSettings {
    #[frb(ignore)]
    pub(crate) fn of(s: lumit_core::camera_options::CameraSettings) -> Self {
        Self {
            two_node: s.two_node,
            depth_of_field: s.depth_of_field,
            lock_to_zoom: s.lock_to_zoom,
            film_size_mm: s.film_size_mm,
            px_per_metre: s.px_per_metre,
        }
    }

    #[frb(ignore)]
    pub(crate) fn core(
        self,
        lens: Option<Box<lumit_core::camera_lens::CameraLens>>,
    ) -> lumit_core::camera_options::CameraSettings {
        lumit_core::camera_options::CameraSettings {
            two_node: self.two_node,
            depth_of_field: self.depth_of_field,
            lock_to_zoom: self.lock_to_zoom,
            film_size_mm: self.film_size_mm,
            px_per_metre: self.px_per_metre,
            lens,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BridgeCameraLensChoice {
    pub drives: bool,
    pub lens_model: u32,
    pub kept: Option<BridgeLens>,
    pub character: f64,
}

impl LayerReference {
    #[frb(sync)]
    pub fn get_camera_lens(&self) -> Result<Option<BridgeCameraLensChoice>, BridgeError> {
        let lumit_core::model::LayerKind::Camera { options, .. } = self.item()?.kind else {
            return Ok(None);
        };
        Ok(options.lens.map(|l| BridgeCameraLensChoice {
            drives: l.drives,
            lens_model: l.lens_model,
            kept: l.kept.and_then(|(name, text)| parsed(&text, &name)),
            character: f64::from(l.character),
        }))
    }

    #[frb(sync)]
    pub fn set_camera_settings_and_lens(
        &self,
        settings: BridgeCameraSettings,
        lens: Option<BridgeCameraLensChoice>,
    ) -> Result<(), BridgeError> {
        let lumit_core::model::LayerKind::Camera { options: was, .. } = self.item()?.kind else {
            return Err(BridgeError::NotCamera);
        };
        let lens = lens.map(|l| {
            let unread = was
                .lens
                .as_ref()
                .filter(|w| w.lens_model == l.lens_model)
                .and_then(|w| w.kept.clone())
                .filter(|(_, text)| lens::rows(text).is_none());
            Box::new(lumit_core::camera_lens::CameraLens {
                drives: l.drives,
                lens_model: l.lens_model,
                kept: l
                    .kept
                    .map(|k| {
                        let text = lens::write(&rows_of(&k));
                        (k.name, text)
                    })
                    .or(unread),
                character: l.character as f32,
            })
        });
        self.commit(lumit_core::ops::Op::SetCameraSettings {
            comp: self.comp_id,
            layer: self.layer_id,
            settings: settings.core(lens),
        })
    }

    #[frb(sync)]
    pub fn camera_lens_rows(&self, at_frame: i64) -> Result<Vec<BridgeParamValue>, BridgeError> {
        let doc = self.document()?;
        let comp = doc.comp(self.comp_id).ok_or(BridgeError::InvalidItem)?;
        let layer = comp
            .layers
            .iter()
            .find(|l| l.id == self.layer_id)
            .ok_or(BridgeError::InvalidLayer)?;
        let at = comp
            .frame_rate
            .time_of_frame(at_frame.max(0))
            .map_err(|_| BridgeError::InvalidTime)?;
        let context = lumit_core::model::comp_context(&doc, comp, at.0.to_f64());
        let mut out = Vec::new();
        let headers = comp.groups.iter().flat_map(|group| &group.effects);
        for e in lumit_core::planes::sources::worn(layer).chain(headers) {
            let Some(def) = lumit_core::fx::builtins::def(&e.effect.match_name) else {
                continue;
            };
            for (row, v) in lumit_core::fx::optics::state::driven_rows(def, e, &context) {
                let kind = def
                    .schema()
                    .params
                    .iter()
                    .find(|p| p.id == row)
                    .map(|p| &p.kind);
                out.push(BridgeParamValue {
                    id: format!("{}/{row}", e.id),
                    value: match kind {
                        Some(lumit_core::fx::schema::ParamKind::Choice { .. }) => {
                            BridgeEffectValue::Choice(v as u32)
                        }
                        Some(lumit_core::fx::schema::ParamKind::Bool { .. }) => {
                            BridgeEffectValue::Bool(v != 0.0)
                        }
                        _ => BridgeEffectValue::Float(BridgeScalar::Static(v)),
                    },
                });
            }
        }
        Ok(out)
    }
}
