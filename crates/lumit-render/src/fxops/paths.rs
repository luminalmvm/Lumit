use lumit_core::fx::params::{ParamId, Params};
use lumit_core::mask::MaskPolyline;

pub(crate) fn px_scale(params: Params<'_>) -> f32 {
    params
        .float(ParamId::new("derived.px_scale"), 1.0)
        .max(1e-6)
}

pub(crate) fn moved(paths: &[MaskPolyline], by: [i32; 2], px_scale: f32) -> Vec<MaskPolyline> {
    let inset = by.map(|n| n as f32 / px_scale);
    paths
        .iter()
        .map(|path| {
            let mut path = path.clone();
            for point in &mut path.points {
                point[0] += inset[0];
                point[1] += inset[1];
            }
            path
        })
        .collect()
}
