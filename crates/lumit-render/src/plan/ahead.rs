use lumit_core::fx::temporal::{stack_is_temporal, stack_temporal_window, FlowWant};
use lumit_core::model::Layer;
use lumit_core::pixels::{frame_pick, measured_frame};
use lumit_core::sequence::{active_clip, list::Clips, Clip, ClipSource};

use super::PlanContext;
use crate::decode::{CompJob, ShutterSample};

type Offset = (i32, Vec<(i32, FlowWant)>);

pub(super) fn measures(offset: &Offset) -> bool {
    offset.1.iter().any(|(_, want)| *want == FlowWant::Full)
}

pub(super) fn neighbours(
    layer: &Layer,
    (lt, dt): (f64, f64),
    wants: &[(i32, FlowWant)],
    from: usize,
    (fps, frames): (f64, usize),
) -> (Vec<(i32, usize)>, f32) {
    let (fx, on) = (&layer.effects, layer.switches.fx);
    let mut share = 1.0;
    if !stack_is_temporal(fx, on) {
        return (Vec::new(), share);
    }
    let _on = lumit_core::expression::OnLayer::of(layer, lt);
    let window = stack_temporal_window(fx, on, lt / dt, 1.0 / dt);
    let read = window.into_iter().filter(|&o| o != 0).map(|o| {
        let then = layer.source_time_at(lt + f64::from(o) * dt);
        if !wants.contains(&(o, FlowWant::Full)) {
            return (o, frame_pick(then, fps, frames, false, None).0);
        }
        let moved = (then - layer.source_time_at(lt)) * fps;
        let (frame, part) = measured_frame(from, moved, frames);
        if o == 1 {
            share = part;
        }
        (o, frame)
    });
    (read.collect(), share)
}

pub(super) fn on_clip(
    ctx: &PlanContext<'_>,
    clip: &Clip,
    (lt, then): (f64, f64),
    from: Option<usize>,
) -> Option<(usize, f32)> {
    let ClipSource::Footage(item) = clip.source else {
        return None;
    };
    let (_, probe) = crate::source::effective_media(ctx.doc, ctx.probes, item)?;
    let (fps, _, _, frames) = probe.video()?;
    let now = clip.held_source_time(lt);
    let from = from.unwrap_or_else(|| frame_pick(now, fps, frames, false, None).0);
    let moved = (clip.held_source_time(then) - now) * fps;
    Some(measured_frame(from, moved, frames))
}

pub(super) fn clip_neighbour(
    ctx: &PlanContext<'_>,
    clips: &Clips,
    (lt, then): (f64, f64),
    job: &mut CompJob,
    (o, shown): (i32, usize),
) {
    let wanted = job.flow_neighbours.contains(&(o, FlowWant::Full));
    let on = active_clip(clips, lt).filter(|_| wanted);
    let on = on.filter(|clip| clip.contains(then));
    let step = on.and_then(|clip| on_clip(ctx, clip, (lt, then), Some(job.source_frame)));
    let (frame, part) = step.unwrap_or((shown, 1.0));
    job.temporal.push((o, frame));
    if o == 1 && job.flow.is_some() {
        job.share = part;
    }
}

pub(super) fn clip_moment(
    ctx: &PlanContext<'_>,
    clips: &Clips,
    (lt, then): (f64, f64),
    job: &mut CompJob,
) {
    if job.blend.is_some() || !job.cuts.is_empty() {
        return;
    }
    let on = active_clip(clips, lt).filter(|clip| clip.contains(then));
    if let Some((frame, _)) = on.and_then(|clip| on_clip(ctx, clip, (lt, then), None)) {
        job.blend = stepped(frame, job.source_frame);
        job.source_frame = frame;
    }
}

fn stepped(frame: usize, shown: usize) -> Option<(usize, f32)> {
    (frame != shown).then_some((frame, 0.0))
}

pub(super) fn between(
    now: f64,
    then: f64,
    (fps, frames): (f64, usize),
) -> (usize, Option<(usize, f32)>) {
    let pick = |source| frame_pick(source, fps, frames, false, None).0;
    let (frame, _) = measured_frame(pick(now), (then - now) * fps, frames);
    (frame, stepped(frame, pick(then)))
}

pub(super) fn push_moments(
    shutter: &mut Vec<ShutterSample>,
    (layer, lt): (&Layer, f64),
    moments: impl Iterator<Item = (f64, f64)>,
    (fps, frames): (f64, usize),
) {
    let now = layer.source_time_at(lt);
    for (offset, then) in moments {
        let filed = |s: &ShutterSample| s.offset.to_bits() == offset.to_bits();
        if offset == 0.0 || shutter.iter().any(filed) {
            continue;
        }
        let (source_frame, blend) = between(now, layer.source_time_at(then), (fps, frames));
        shutter.push(ShutterSample {
            offset,
            source_frame,
            blend,
        });
    }
}
