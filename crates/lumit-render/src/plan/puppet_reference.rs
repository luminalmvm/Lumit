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
    rebuilt: impl Iterator<Item = (f64, f64, bool)>,
    whole: Option<usize>,
    t: f64,
    comp_dt: f64,
    (fps, sample_fps): (f64, Option<f64>),
    src_frames: usize,
) {
    let reference = moment(layer)
        .zip(layer.puppet.as_ref())
        .map(|(tau, puppet)| {
            let source = layer.source_time_at(puppet.reference_time.to_f64());
            (super::moment_offset(tau, t, comp_dt), source)
        });
    let wanted = reference.filter(|&(_, source)| {
        let frame = lumit_core::pixels::frame_pick(source, fps, src_frames, false, None).0;
        whole != Some(frame)
    });
    let rebuilt = rebuilt.map(|(offset, lt, mixed)| {
        let (offset, source) = reference
            .filter(|(at, _)| at.to_bits() == offset.to_bits())
            .unwrap_or_else(|| (offset, layer.source_time_at(lt)));
        (offset, source, mixed)
    });
    let wanted = wanted.map(|(offset, source)| (offset, source, false));
    let rate = (fps, sample_fps);
    super::moments::push_moments(shutter, rebuilt.chain(wanted), rate, src_frames);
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
