use lumit_core::fx::effects::film_strip::{cell_width_of, whole};
use lumit_core::model::Layer;

use crate::decode::neighbour_frames::Cells;

const LEAST: u32 = 32;

pub(super) fn window(layer: &Layer, lt: f64, comp_dt: f64) -> Vec<i32> {
    let (fx, on) = (&layer.effects, layer.switches.fx);
    if !lumit_core::fx::temporal::stack_is_temporal(fx, on) {
        return Vec::new();
    }
    let window =
        lumit_core::fx::temporal::stack_temporal_window(fx, on, lt / comp_dt, 1.0 / comp_dt);
    let strip = cell_width_of(fx, on, lt).is_some();
    window.into_iter().filter(|&o| o != 0 || strip).collect()
}

pub(super) fn of(
    layer: &Layer,
    (lt, comp_dt): (f64, f64),
    target_width: Option<u32>,
    natural_w: u32,
) -> Option<Cells> {
    let cell = cell_width_of(&layer.effects, layer.switches.fx, lt)?;
    let all = target_width.unwrap_or(natural_w);
    let least = (all as f32 * cell / natural_w.max(1) as f32).max(LEAST as f32);
    let mut width = all;
    while (width / 2) as f32 >= least {
        width /= 2;
    }
    let frame = lt / comp_dt;
    let past = frame - whole(frame);
    Some(Cells { width, past })
}
