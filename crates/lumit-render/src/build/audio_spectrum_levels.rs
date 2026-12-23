//! What Audio spectrum is handed beside its op: this frame's reading of the
//! sound, in the points for the cache key and the unshifted arc for drawing, in the slot
//! its hidden row keeps. The tap is the one the drivers hear, so the bars and an
//! Audio level on the same sound can't disagree.

use std::sync::Arc;

use lumit_core::expression::ExpressionContext;
use lumit_core::fx::effects::audio_spectrum::{path_at, sound::reading, LEVELS_ROW};
use lumit_core::mask::MaskPolyline;
use lumit_core::model::{Composition, Document, EffectInstance, Layer};

pub(super) fn at(
    doc: &Arc<Document>,
    comp: &Composition,
    e: &EffectInstance,
    param: &str,
    layer: Option<&Layer>,
    lt: f64,
    t_comp: f64,
) -> MaskPolyline {
    if param != LEVELS_ROW {
        return path_at(e, layer, lt);
    }
    let clocks = lumit_core::group::retime::GroupClocks::new(comp);
    let layer = layer.map(|l| l.id);
    let context = Arc::new(ExpressionContext {
        document: doc.clone(),
        comp: Some(comp.id),
        layer,
        comp_time: layer.map_or(t_comp, |id| clocks.comp_time(id, t_comp)),
        current_depth: 0,
        inputs: None,
    });
    let audio = crate::audio_tap::DocumentAudio::new(doc, comp, t_comp);
    let found = reading(e, lt, comp.frame_rate.fps(), &context, Some(&audio));
    MaskPolyline {
        points: found.iter().map(|&level| [level, 0.0]).collect(),
        arc: found,
        ..MaskPolyline::default()
    }
}
