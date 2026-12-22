//! What Audio spectrum is handed beside its op: this frame's reading of the
//! sound, in the points for the cache key and the unshifted arc for drawing, in the slot
//! its hidden row keeps. The tap is the one the drivers hear, so the bars and an
//! Audio level on the same sound can't disagree.

use lumit_core::fx::effects::audio_spectrum::{path_at, sound::reading, LEVELS_ROW};
use lumit_core::mask::MaskPolyline;
use lumit_core::model::{EffectInstance, Layer};

use super::mask_paths::Reading;

pub(super) fn at(
    e: &EffectInstance,
    param: &str,
    layer: Option<&Layer>,
    lt: f64,
    from: &Reading<'_>,
) -> MaskPolyline {
    if param != LEVELS_ROW {
        return path_at(e, layer, lt);
    }
    let found = reading(e, lt, from.fps, from.context, Some(from.audio));
    MaskPolyline {
        points: found.iter().map(|&level| [level, 0.0]).collect(),
        arc: found,
        ..MaskPolyline::default()
    }
}
