use super::Clip;
use crate::model::Composition;
use crate::time::layer_time;

pub(super) fn source_time(clip: &Clip, nested: &Composition, lt: f64) -> f64 {
    let last = nested.duration.0.to_f64() - 1.0 / nested.frame_rate.fps().max(1.0);
    if clip.retime.is_some() {
        return clip.held_source_time(lt).min(last).max(0.0);
    }
    if let Some(timing) = nested.template_timing() {
        let ends = clip.inputs.as_ref().map_or(
            crate::template::time::Ends::BOTH,
            crate::fx::effects::template::ends,
        );
        let along = layer_time(lt, clip.place_start);
        return crate::template::time::copy_time(timing, ends, clip.place_duration.to_f64(), along)
            .min(last)
            .max(0.0);
    }
    let Ok(offset) = clip.place_start.checked_sub(clip.source_in) else {
        return clip.held_source_time(lt);
    };
    let (a, b) = (clip.source_in.to_f64(), clip.source_out.to_f64());
    layer_time(lt, offset).max(a.min(b)).min(a.max(b))
}
