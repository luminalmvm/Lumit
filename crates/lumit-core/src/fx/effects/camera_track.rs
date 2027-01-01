//! Camera track (docs/08 §3.85): the handle for a camera solve.
//!
//! **In plain terms.** Drop this on the footage you want tracked and press
//! Analyse. The effect itself does nothing to the picture — it is not a look,
//! it is a *button and a readout*. The work happens on its own thread, on the
//! whole unaltered source clip, and what comes back is a solved camera
//! path a Camera layer can be linked to. You keep editing while it runs, which
//! is the working shape After Effects has and the owner asked for.
//!
//! The status readout is *not* a parameter. Faking it as a string row would put
//! a progress bar in the save file.

use crate::fx::{registry::EffectDef, registry::EffectMetadata, schema::EffectSchema};
use crate::model::{EffectInstance, Layer};
use lumit_fx_macros::Effect;
use uuid::Uuid;

pub const DENSITY_OPTIONS: &[&str] = &["Low", "Normal", "High"];

/// The default Feature density index — Normal, which is
/// `TrackSettings::default()` exactly.
pub const DENSITY_DEFAULT: u32 = 1;

/// What one Feature density option means to the tracker: `(buckets across,
/// buckets down, best-N per bucket)` — the `grid` and `per_bucket` fields of
/// `lumit_track::TrackSettings` (docs/impl/tracking.md §2).
///
/// The table lives here rather than in `lumit-track` because the *choice* is a
/// control on this effect and the crate that owns the control cannot depend on
/// the crate that owns the tracker (docs/05: engine crates, one direction).
pub const DENSITY: [(usize, usize, usize); 3] = [(12, 12, 1), (16, 16, 2), (20, 20, 3)];

/// The detection grid and per-bucket count for a stored Feature density index.
/// An index this build does not know reads as Normal — the tasteful default,
/// never a fault (14-ENGINEERING-RULES §4).
#[must_use]
pub fn density(index: u32) -> (usize, usize, usize) {
    *DENSITY
        .get(index as usize)
        .unwrap_or(&DENSITY[DENSITY_DEFAULT as usize])
}

#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "camera_track",
    label = "3D camera track",
    version = 1,
    category = Utility,
    cost = Trivial,
    roi = Exact,
    // No picture, so no matte — the Controls family's `None`, for an effect
    // that is a handle rather than an image operation.
    matte = false,
)]
pub struct CameraTrack {
    #[action(label = "Analyse")]
    pub analyse: (),
    /// Stop a running analysis. Live only while one is running.
    #[action(label = "Cancel")]
    pub cancel: (),
    #[choice(options = DENSITY_OPTIONS, default = DENSITY_DEFAULT, label = "Feature density")]
    pub density: u32,
    /// The lens in millimetres on 35 mm film, as a camera's own Focal length row
    /// reads. Nought leaves the solve to work it out.
    #[slider(
        label = "Focal length",
        min = 0.0,
        max = 300.0,
        default = 0.0,
        hard_min = 0.0,
        unit = Raw
    )]
    pub focal_length: f32,
    /// Whether the layer's masks exclude regions from tracking (the mask
    /// carriage, which the tracker reads). On by default: a mask drawn on a
    /// tracked layer is almost always drawn round the thing that moves.
    #[toggle(default = true, label = "Use masks")]
    pub use_masks: bool,
    #[choice(options = *crate::planes::FRAMES_OPTIONS, default = 0, label = "Frames")]
    pub frames: u32,
    #[toggle(default = true, label = "Show points")]
    pub show_points: bool,
}

pub struct CameraTrackDef;

pub const REMOVED_KEY: &str = "camera_track_removed";
pub const REMOVED_UNIT: f64 = 0.1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Removed {
    pub track: u32,
    pub frame: i64,
    pub at: [i64; 2],
}

#[must_use]
pub fn removed(inst: &EffectInstance) -> Vec<Removed> {
    let entry = |v: &serde_json::Value| {
        let n = |k: usize| v.get(k)?.as_i64();
        Some(Removed {
            track: u32::try_from(n(0)?).ok()?,
            frame: n(1)?,
            at: [n(2)?, n(3)?],
        })
    };
    let list = inst.extra.get(REMOVED_KEY).and_then(|v| v.as_array());
    let mut out: Vec<Removed> = list.into_iter().flatten().filter_map(entry).collect();
    out.sort_unstable();
    out.dedup();
    out
}

#[must_use]
pub fn with_removed(inst: &EffectInstance, more: &[Removed]) -> EffectInstance {
    let mut all = removed(inst);
    all.extend_from_slice(more);
    all.sort_unstable();
    all.dedup();
    let mut out = inst.clone();
    if all.is_empty() {
        out.extra.remove(REMOVED_KEY);
        return out;
    }
    let list = all
        .iter()
        .map(|r| serde_json::json!([r.track, r.frame, r.at[0], r.at[1]]))
        .collect();
    out.extra
        .insert(REMOVED_KEY.to_owned(), serde_json::Value::Array(list));
    out
}

#[must_use]
pub fn repaired(source: Uuid, removed: &[Removed]) -> Uuid {
    if removed.is_empty() {
        return source;
    }
    let mut h = blake3::Hasher::new();
    h.update(b"lumit-track/removed/");
    h.update(source.as_bytes());
    for r in removed {
        h.update(&r.track.to_le_bytes());
        for v in [r.frame, r.at[0], r.at[1]] {
            h.update(&v.to_le_bytes());
        }
    }
    let mut id = [0u8; 16];
    id.copy_from_slice(&h.finalize().as_bytes()[..16]);
    uuid::Builder::from_custom_bytes(id).into_uuid()
}

pub fn filed_under<'a>(source: Uuid, worn: impl IntoIterator<Item = &'a EffectInstance>) -> Uuid {
    let ours = |e: &&EffectInstance| e.effect.match_name == crate::track::CAMERA_TRACK;
    let inst = worn.into_iter().filter(ours).min_by_key(|e| !e.enabled);
    inst.map_or(source, |e| repaired(source, &removed(e)))
}

#[must_use]
pub fn solve_id(layer: &Layer) -> Option<Uuid> {
    let source = crate::track::tracked_source_id(layer)?;
    Some(filed_under(source, crate::planes::sources::worn(layer)))
}

impl EffectDef for CameraTrackDef {
    fn schema(&self) -> &'static EffectSchema {
        &<CameraTrack as EffectMetadata>::SCHEMA
    }

    /// It renders identity. The resolve step pushes no op for it, exactly as it
    /// pushes none for the Controls family — a different reason for the same
    /// honest answer: this one holds a *job*, not a value.
    fn is_image_op(&self) -> bool {
        false
    }
}
