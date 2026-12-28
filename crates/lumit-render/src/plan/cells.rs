use lumit_core::expression::OnLayer;
use lumit_core::fx::effects::film_strip::picture_width_of;
use lumit_core::fx::effects::film_strip::reel::whole;
use lumit_core::model::Layer;

use crate::decode::neighbour_frames::Cells;

const LEAST: f32 = 32.0;
const SPARE: f32 = 1.25;

pub(super) fn window(layer: &Layer, lt: f64, comp_dt: f64) -> Vec<i32> {
    let (fx, on) = (&layer.effects, layer.switches.fx);
    if !lumit_core::fx::temporal::stack_is_temporal(fx, on) {
        return Vec::new();
    }
    let _on = OnLayer::of(layer, lt);
    let window =
        lumit_core::fx::temporal::stack_temporal_window(fx, on, lt / comp_dt, 1.0 / comp_dt);
    let strip = picture_width_of(fx, on, lt, (1.0, 1.0)).is_some();
    window.into_iter().filter(|&o| o != 0 || strip).collect()
}

pub(super) fn of(
    layer: &Layer,
    (lt, comp_dt): (f64, f64),
    target_width: Option<u32>,
    (natural_w, natural_h): (u32, u32),
) -> Option<Cells> {
    let _on = OnLayer::of(layer, lt);
    let natural = [natural_w, natural_h].map(|side| side.max(1) as f32);
    let shown = picture_width_of(
        &layer.effects,
        layer.switches.fx,
        lt,
        (natural[0], natural[1]),
    )?;
    let all = target_width.unwrap_or(natural_w);
    let least = (all as f32 * shown * SPARE / natural[0]).max(LEAST);
    let mut width = all;
    while (width / 2) as f32 >= least {
        width /= 2;
    }
    let frame = lt / comp_dt;
    let past = frame - whole(frame);
    Some(Cells { width, past })
}
