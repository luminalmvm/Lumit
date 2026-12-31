use super::{finite, CloudLayer, Gas, GasView, GpuGas};
use crate::fx::volumetric::lens::MOST_TEXELS;
use glam::Vec3;

pub const SHUTTER_MOST: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct Lens {
    pub(crate) reach: f32,
    pub(crate) focus: f32,
    pub(crate) widest: f32,
}

impl Gas {
    pub(crate) fn ahead(&self) -> bool {
        self.lens.is_some() || self.samples > 1
    }
}

pub(super) fn lens(view: &GasView, clouds: &[&CloudLayer]) -> Option<Lens> {
    let lens = view.lens?;
    let reach = lens.reach / view.pixel[0].max(1e-6);
    let wide = |t: f32| reach * (t - lens.focus).abs() / t.max(1e-3);
    let depth =
        |p: Vec3| (p - Vec3::from(view.eye)).dot(Vec3::from(view.forward)) / view.zoom.max(1e-3);
    let mut widest = 0.0f32;
    for c in clouds {
        if c.endless {
            widest = MOST_TEXELS;
            continue;
        }
        let [x, y, z, o] = c.from_box.map(Vec3::from);
        for k in 0..8u8 {
            let on = |bit: u8| f32::from(k >> bit & 1);
            let t = depth(o + x * on(0) + y * on(1) + z * on(2));
            widest = widest.max(if t > 0.0 { wide(t) } else { MOST_TEXELS });
        }
    }
    let widest = widest.min(MOST_TEXELS);
    (reach > 0.0 && widest >= 0.5).then_some(Lens {
        reach,
        focus: lens.focus,
        widest,
    })
}

pub(super) fn turn(c: &CloudLayer) -> (f64, f64) {
    f64::from(finite(c.streak_direction, 0.0))
        .to_radians()
        .sin_cos()
}

pub(super) fn blown(c: &CloudLayer, t: f64) -> [f64; 3] {
    let wind = f64::from(finite(c.wind_speed, 0.0)) * t;
    let wa = f64::from(finite(c.wind_direction, 0.0)).to_radians();
    let (x, z) = (-wind * wa.sin(), -wind * wa.cos());
    if !c.endless || c.streaks <= 0.0 {
        return [x, 0.0, z];
    }
    let (sin, cos) = turn(c);
    [x * cos + z * sin, 0.0, z * cos - x * sin]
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
