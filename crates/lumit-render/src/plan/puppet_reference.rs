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
    (rebuilt, between): (&[f64], &[f64]),
    whole: Option<usize>,
    t: f64,
    comp_dt: f64,
    (fps, sample_fps): (f64, Option<f64>),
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
    super::moments::push_moments(
        shutter,
        (&moments, between),
        t,
        comp_dt,
        (fps, sample_fps),
        src_frames,
        source_at,
    );
}
