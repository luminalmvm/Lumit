use lumit_core::fx::phys::emit_plan;
use lumit_gpu::fx::phys_draw::{DrawCamera, DrawLight, DrawPipelines, LightSum, QUEUE_JOBS};
use lumit_gpu::fx::phys_trace::{TraceInputs, TracePipe, TraceState, Traced};
use lumit_gpu::GpuContext;

use crate::sim::phys::Walked;
use crate::sim::Source;

#[derive(Default)]
pub(super) struct Kept {
    pipes: Vec<(u32, TracePipe)>,
    state: Option<TraceState>,
}

pub(super) struct Look<'a> {
    pub(super) bytes: &'a [u8],
    pub(super) heat: &'a wgpu::Texture,
    pub(super) lit: &'a wgpu::Buffer,
    pub(super) step: f32,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn lay(
    ctx: &GpuContext,
    src: &Source<'_>,
    walked: &Walked,
    (pipes, sum): (&DrawPipelines, &LightSum),
    camera: &DrawCamera,
    light: &DrawLight,
    look: Look<'_>,
    occluder: Option<&wgpu::Texture>,
    kept: &mut Kept,
) -> bool {
    let Some(dt) = walked.seconds(src) else {
        return false;
    };
    let [open, close] = camera.shutter.map(f64::from);
    let slack = dt * 1e-4;
    if dt <= 0.0 || open < -slack || close > dt + slack || close <= open {
        return false;
    }
    let Some(parts) = crate::sim::phys::parts_at(src, walked) else {
        return false;
    };
    if !kept.pipes.iter().any(|(p, _)| *p == parts) {
        let Some(phys) = crate::sim::phys::pipes(ctx) else {
            return false;
        };
        let words = emit_plan::kernel_words();
        let Some(pipe) = TracePipe::new(ctx, &phys, &words, parts, &crate::cancel::requested)
        else {
            if crate::cancel::requested() {
                crate::cancel::cut_short();
            }
            return false;
        };
        if crate::sim::unmade::refused(ctx, src.inst.id, &pipe.pipeline) {
            return false;
        }
        kept.pipes.push((parts, pipe));
    }
    let bytes = walked.work.state.size();
    if kept.state.as_ref().is_none_or(|s| s.bytes() != bytes) {
        kept.state = None;
        kept.state = crate::sim::phys::with_room(
            ctx,
            || TraceState::new(ctx, bytes),
            || (bytes, ctx.ledger().free(lumit_budget::Tier::Vram)),
        );
    }
    let pipe = kept
        .pipes
        .iter()
        .find(|(p, _)| *p == parts)
        .map(|(_, pipe)| pipe);
    let (Some(pipe), Some(state)) = (pipe, kept.state.as_ref()) else {
        return false;
    };
    let alive = walked.work.alive(ctx).unwrap_or(walked.work.cap);
    let view = pipes.view_buffer(ctx, sum, camera, light);
    let inputs = TraceInputs {
        light: sum.light(),
        queue: sum.queue(),
        view: &view,
        look: look.bytes,
        heat: look.heat,
        lit: look.lit,
        occluder,
    };
    let group = pipe.group(ctx, &inputs);
    let steps = ((close - open) / f64::from(look.step.max(1e-6))).ceil() + 2.0;
    let worst = steps.min(f64::from(QUEUE_JOBS)) as u32 * 3 + 1;
    let traced = Traced {
        pipe,
        group: &group,
        state,
        per_cut: QUEUE_JOBS / worst,
        alive,
    };
    let mut flush = || pipes.lay_queued(ctx, sum, camera, light, occluder);
    let done = crate::sim::phys::trace(ctx, src, walked, &traced, &mut flush);
    if done {
        flush();
    }
    done
}
