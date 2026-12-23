//! What Audio spectrum is handed beside its op: this frame's reading of the
//! sound, in the points for the cache key and the unshifted arc for drawing, in the slot
//! its hidden row keeps. The tap is the one the drivers hear, so the bars and an
//! Audio level on the same sound can't disagree.

use std::sync::Arc;

use lumit_core::expression::ExpressionContext;
use lumit_core::fx::effects::audio_spectrum::{path_at, sound::reading, LEVELS_ROW, MATCH_NAME};
use lumit_core::mask::MaskPolyline;
use lumit_core::model::{EffectInstance, EffectNamespace, Layer};

use crate::audio_tap::DocumentAudio;

pub(super) fn at(
    e: &EffectInstance,
    param: &str,
    layer: Option<&Layer>,
    lt: f64,
    fps: f64,
    context: &Arc<ExpressionContext>,
    audio: &DocumentAudio<'_>,
) -> MaskPolyline {
    if param != LEVELS_ROW {
        return path_at(e, layer, lt);
    }
    let found = reading(e, lt, fps, context, Some(audio));
    MaskPolyline {
        points: found.iter().map(|&level| [level, 0.0]).collect(),
        arc: found,
        ..MaskPolyline::default()
    }
}

pub(super) fn in_graph(
    e: &EffectInstance,
    host: Option<&Layer>,
    lt: f64,
    fps: f64,
    context: &Arc<ExpressionContext>,
    audio: &DocumentAudio<'_>,
) -> Vec<MaskPolyline> {
    if e.effect.namespace != EffectNamespace::Builtin || e.effect.match_name != MATCH_NAME {
        return Vec::new();
    }
    lumit_core::fx::builtins::schema(MATCH_NAME)
        .into_iter()
        .flat_map(|schema| schema.mask_paths())
        .map(|(param, _)| at(e, param, host, lt, fps, context, audio))
        .collect()
}

pub(crate) fn moved(
    slots: &[MaskPolyline],
    params: lumit_core::fx::params::Params<'_>,
    by: [f32; 2],
) -> Vec<MaskPolyline> {
    use lumit_core::fx::effects::audio_spectrum::AudioSpectrum;
    let px_scale = params
        .float(AudioSpectrum::DERIVED_PX_SCALE, 1.0)
        .max(f32::EPSILON);
    let rows = lumit_core::fx::builtins::schema(MATCH_NAME)
        .into_iter()
        .flat_map(|schema| schema.mask_paths());
    slots
        .iter()
        .zip(rows)
        .map(|(slot, (param, _))| {
            let mut slot = slot.clone();
            if param != LEVELS_ROW {
                for point in &mut slot.points {
                    point[0] += by[0] / px_scale;
                    point[1] += by[1] / px_scale;
                }
            }
            slot
        })
        .collect()
}
