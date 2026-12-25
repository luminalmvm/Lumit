use super::{finite, CloudLayer, GasView, GpuGas};

pub const SHUTTER_MOST: usize = 32;

pub(super) fn blown(c: &CloudLayer, t: f64) -> [f64; 3] {
    let wind = f64::from(finite(c.wind_speed, 0.0)) * t;
    let wa = f64::from(finite(c.wind_direction, 0.0)).to_radians();
    [-wind * wa.sin(), 0.0, -wind * wa.cos()]
}

pub(super) fn view_rows(view: &GasView, count: usize) -> [[f32; 4]; 4] {
    let v4 = |v: [f32; 3], w: f32| [v[0], v[1], v[2], w];
    [
        v4(view.eye, view.zoom.max(1.0)),
        v4(view.right, view.comp.0),
        v4(view.down, view.comp.1),
        v4(view.forward, count as f32),
    ]
}

pub(super) fn fill(gpu: &mut GpuGas, samples: &[(GasView, f64)], clouds: &[&CloudLayer]) -> bool {
    let frame = [gpu.eye, gpu.right, gpu.down, gpu.forward];
    gpu.views[..4].copy_from_slice(&frame);
    let samples = &samples[..samples.len().min(SHUTTER_MOST)];
    let mut moving = false;
    for (s, (view, t)) in samples.iter().enumerate() {
        let rows = view_rows(view, clouds.len());
        moving |= rows != frame;
        gpu.views[4 * (s + 1)..4 * (s + 2)].copy_from_slice(&rows);
        for (i, c) in clouds.iter().enumerate().filter(|(_, c)| c.blur) {
            let (now, then) = (blown(c, *t), blown(c, c.time));
            let shift = [
                (now[0] - then[0]) as f32,
                0.0,
                (now[2] - then[2]) as f32,
                0.0,
            ];
            moving |= shift != [0.0; 4];
            gpu.shifts[4 * (s + 1) + i] = shift;
        }
    }
    if moving {
        gpu.shutter[0] = samples.len() as f32;
    }
    moving
}
