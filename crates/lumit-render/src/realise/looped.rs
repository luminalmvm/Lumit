use super::Realiser;
use crate::draw::{CompLayerDraw, LayerInputDraw};
use lumit_core::fx::effects::time_loop::TimeLoop;
use lumit_core::fx::schema::{BLEND_ID, MIX_ID};

pub(super) fn looped_at(l: &CompLayerDraw) -> Option<usize> {
    let ops: Vec<_> = l.fx.iter().collect();
    let at = ops.iter().rposition(|op| {
        op.def.schema().match_name == "time_loop"
            && op.params.float(TimeLoop::DERIVED_OWN, 0.0) > 0.5
            && op.params.float(MIX_ID, 100.0) >= 100.0
            && op.params.choice(BLEND_ID, 0) == 0
    })?;
    let (above, down_to) = (&ops[..at], &ops[..=at]);
    let slot = above
        .iter()
        .filter(|op| lumit_core::fx::moments::takes_layer_pictures(op.def))
        .count();
    let gate = above
        .iter()
        .filter(|op| op.def.schema().matte.param().is_some())
        .count();
    let shown = match l.dof_inputs.get(slot) {
        Some(LayerInputDraw::Several(list)) => {
            matches!(list.first(), Some(LayerInputDraw::Layer(_)))
        }
        _ => false,
    };
    let gated = !matches!(l.mattes.get(gate), None | Some(LayerInputDraw::Absent));
    let read_later = l.dof_inputs.iter().chain(&l.mattes).any(reads_an_effect);
    let grows = l.fx.room() != [0, 0]
        || l.points_schedules
            .iter()
            .any(|s| s.grow != [0, 0] || !s.late.is_empty())
        || down_to.iter().any(|op| {
            op.def.spread_px(op.params) != [0.0; 2] || op.def.grows(op.params, 64, 64) != [0, 0]
        });
    let kept = shown
        && !gated
        && !read_later
        && !grows
        && l.flow_below.is_empty()
        && crate::sim::maps::own_input_at(&l.fx).is_none();
    kept.then_some(at)
}

fn reads_an_effect(slot: &LayerInputDraw) -> bool {
    match slot {
        LayerInputDraw::EffectOutput(_)
        | LayerInputDraw::EffectKey(_)
        | LayerInputDraw::Late(_) => true,
        LayerInputDraw::Several(list) => list.iter().any(reads_an_effect),
        _ => false,
    }
}

impl Realiser<'_> {
    pub(super) fn blank_nested(&self, width: u32, height: u32) -> wgpu::Texture {
        let scale = self
            .within_limit(width, height)
            .map_or(self.render_scale, |fitted| fitted.render_scale);
        let (w, h) = lumit_gpu::composite::scaled_size(width, height, scale);
        self.transparent(w, h)
    }
}
