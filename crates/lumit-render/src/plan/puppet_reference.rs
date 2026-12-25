use crate::decode::ShutterSample;
use lumit_core::model::Layer;

pub(crate) fn moment(layer: &Layer) -> Option<f64> {
    let puppet = layer.puppet.as_ref()?;
    Some(puppet.reference_time.to_f64() + layer.start_offset.0.to_f64())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn push_layer_moments(
    shutter: &mut Vec<ShutterSample>,
    layer: &Layer,
    rebuilt: &[f64],
    whole: Option<usize>,
    t: f64,
    comp_dt: f64,
    fps: f64,
    src_frames: usize,
) {
    let reference = moment(layer);
    let source_at = |tau: f64| {
        let lt = match &layer.puppet {
            Some(puppet) if reference == Some(tau) => puppet.reference_time.to_f64(),
            _ => lumit_core::time::layer_time(tau, layer.start_offset.0),
        };
        layer.source_time_at(lt)
    };
    let wanted = reference.filter(|&tau| {
        let frame = lumit_core::pixels::frame_pick(source_at(tau), fps, src_frames, false, None).0;
        whole != Some(frame)
    });
    let moments: Vec<f64> = rebuilt.iter().copied().chain(wanted).collect();
    super::moments::push_moments(shutter, &moments, t, comp_dt, fps, src_frames, source_at);
}

pub(super) fn clip_frame(
    job: &mut crate::decode::CompJob,
    shown: lumit_core::sequence::Shown<'_>,
    layer: &Layer,
    dt: f64,
    frame: impl Fn(&lumit_core::sequence::Clip, f64) -> Option<crate::decode::CompJob>,
) {
    use crate::decode::Cut;
    use lumit_core::sequence::Shown;
    let mut add = |clip: &lumit_core::sequence::Clip| {
        let Some(block) = clip.puppet.as_ref() else {
            return;
        };
        let local = clip.place_start.to_f64() + block.reference_time.to_f64();
        let delta =
            super::moments::moment_offset(layer.start_offset.0.to_f64() + local, job.at, dt);
        if delta == 0.0
            || job
                .cuts
                .iter()
                .any(|c| matches!(c, Cut::Moment(at, _) if *at == delta))
        {
            return;
        }
        let Some(reference) = frame(clip, local) else {
            return;
        };
        if reference.item != job.item
            || reference.source_frame != job.source_frame
            || job.blend.is_some()
        {
            job.cuts.push(Cut::Moment(delta, Some(reference)));
        }
    };
    match shown {
        Shown::Nothing => {}
        Shown::One { clip, .. } => add(clip),
        Shown::Two {
            outgoing, incoming, ..
        } => {
            add(outgoing);
            add(incoming);
        }
    }
}
