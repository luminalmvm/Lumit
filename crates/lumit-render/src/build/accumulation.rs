use std::collections::HashMap;
use std::sync::Arc;

use lumit_core::fx::effects::film_strip;
use lumit_core::fx::moments::own_moments_at;
use lumit_core::fx::schema::MATTE_PARAM;
use lumit_core::fx::temporal::{
    held_in, layer_shutter, stack_accumulation_mb, AccumulationMbParams,
};
use lumit_core::group::retime::{GroupClocks, Moment, On};
use lumit_core::model::{
    CameraPose, Composition, Document, EffectInstance, EffectNamespace, Layer, LayerKind,
    MotionBlur,
};
use lumit_core::sequence::{shown_at, ClipSource, Shown};
use uuid::Uuid;

use super::{below_draws_cloned, repeats, shared_moments};
use crate::cache::NestedKeyer;
use crate::decode::CompLayerPixels;
use crate::draw::{AccumulationBelow, CompLayerDraw, DofInputDraw, LayerInputDraw, ShutterSample};

type Sample = (Vec<CompLayerDraw>, Option<CameraPose>);

#[allow(clippy::too_many_arguments)]
pub(super) fn below(
    doc: &Arc<Document>,
    comp: &Composition,
    layer: &Layer,
    idx: usize,
    (t_comp, frame_t): (f64, f64),
    pixels_by_layer: &HashMap<Uuid, &CompLayerPixels>,
    visited: &mut Vec<Uuid>,
    clone: ((u32, u32), Option<On>, f32),
) -> Option<AccumulationBelow> {
    let clocks = GroupClocks::new(comp);
    let lt = clocks.local_time(layer, t_comp);
    let _on = lumit_core::expression::OnLayer::of(layer, lt);
    let p = stack_accumulation_mb(&layer.effects, layer.switches.fx, lt)?;
    let offsets = p.sample_offsets();
    if offsets.is_empty() {
        return None;
    }
    let dt = 1.0 / comp.frame_rate.fps().max(1.0);
    let force_mb = p.forced_layer_mb();
    let below = &comp.layers[idx + 1..];
    let _open = shared_moments::open();
    let samples = offsets
        .iter()
        .map(|off| {
            let tau = held_in(comp, t_comp + off * dt);
            let mut at_moment_by_layer = pixels_by_layer.clone();
            let bits = off.to_bits();
            let at = Moment::plain(tau);
            let warped = |l: &&Layer| {
                let clocks = &clocks;
                !own_moments_at(doc, comp, clocks, l, &at, frame_t).is_empty()
            };
            let printed = below
                .iter()
                .position(|l| l.is_adjustment() && l.switches.visible && film_strip::on(l))
                .map_or(&[][..], |strip| &below[strip + 1..]);
            let warped: Vec<Uuid> = (below.iter().filter(warped))
                .chain(printed)
                .map(|l| l.id)
                .collect();
            for lp in pixels_by_layer
                .values()
                .filter(|lp| comp.layers.iter().any(|l| l.id == lp.layer))
                .filter(|lp| !warped.contains(&lp.layer))
            {
                match lp.shutter.iter().find(|(o, _)| o.to_bits() == bits) {
                    Some((_, Some(moment))) => at_moment_by_layer.insert(lp.layer, &**moment),
                    Some((_, None)) => at_moment_by_layer.remove(&lp.layer),
                    None => None,
                };
            }
            let moment = shared_moments::Moment {
                doc,
                comp,
                layer: layer.id,
                times: (tau, frame_t),
                force: force_mb,
                clone,
                pixels: &at_moment_by_layer,
            };
            moment.once(|| {
                below_draws_cloned(
                    doc,
                    comp,
                    below,
                    tau,
                    frame_t,
                    force_mb,
                    &at_moment_by_layer,
                    visited,
                    clone,
                    None,
                    false,
                )
            })
        })
        .collect();
    Some(average(&p, samples))
}

pub(super) fn precomp(
    (p, moments): (AccumulationMbParams, Vec<(f64, f64)>),
    now: (f64, f64),
    name: impl Fn(f64, f64) -> Option<u128>,
    mut build: impl FnMut(f64, f64, Option<MotionBlur>) -> Sample,
) -> Option<AccumulationBelow> {
    if p.mix <= 0.0 {
        return None;
    }
    let force = p.forced_layer_mb();
    if force.is_none() && p.blend == 0 {
        let still = name(now.0, now.1);
        if still.is_some() && moments.iter().all(|m| name(m.0, m.1) == still) {
            return None;
        }
    }
    let _open = shared_moments::open();
    let samples = moments
        .into_iter()
        .map(|(at, nt)| Arc::new(build(at, nt, force).into()))
        .collect();
    Some(average(&p, samples))
}

type Shutter = (AccumulationMbParams, Vec<(f64, f64)>);

pub(super) fn over_clips(
    comp: &Composition,
    layer: &Layer,
    clocks: &GroupClocks<'_>,
    t: f64,
) -> Option<Shutter> {
    let LayerKind::Sequence { clips } = &layer.kind else {
        return None;
    };
    let (p, moments) = layer_shutter(comp, layer, clocks, t)?;
    let local = |at| (at, clocks.local_time(layer, at));
    let moments: Vec<_> = moments.into_iter().map(local).collect();
    if let Shown::Two { incoming, .. } = shown_at(clips, clocks.local_time(layer, t)) {
        incoming.drawn_transition().is_none().then_some(())?;
    }
    let mut seen = [false; 3];
    for (_, lt) in moments.iter().copied().chain([local(t)]) {
        let shown = match shown_at(clips, lt) {
            Shown::Nothing => [None, None],
            Shown::One { clip, .. } => [Some(clip), None],
            Shown::Two {
                outgoing, incoming, ..
            } => [Some(outgoing), Some(incoming)],
        };
        for clip in shown.into_iter().flatten() {
            seen[match clip.source {
                ClipSource::Comp(_) => 0,
                ClipSource::Footage(_) => 1,
                ClipSource::Solid(_) | ClipSource::Adjustment => 2,
            }] = true;
        }
    }
    (seen[0] || seen[1] && seen[2]).then_some((p, moments))
}

pub(super) fn clips(
    (doc, comp): (&Arc<Document>, &Composition),
    (layer, clips, matte): (&Layer, &lumit_core::sequence::list::Clips, LayerInputDraw),
    (shutter, now): (Shutter, (f64, f64)),
    keys: Option<&dyn NestedKeyer>,
    mut build: impl FnMut((f64, f64), f64, Option<MotionBlur>) -> Sample,
) -> Option<AccumulationBelow> {
    let mut offsets = shutter.0.sample_offsets().into_iter();
    let name = |at, lt| repeats::clip_name(keys?, (doc, comp), (layer, clips), (at, lt));
    let below = precomp(shutter, now, name, |at, lt, force| {
        build((lt, at), offsets.next().unwrap_or_default(), force)
    })?;
    Some(AccumulationBelow { matte, ..below })
}

fn average(p: &AccumulationMbParams, samples: Vec<Arc<ShutterSample>>) -> AccumulationBelow {
    AccumulationBelow {
        samples,
        mix: (p.blend, p.mix as f32),
        matte: LayerInputDraw::Absent,
        matte_channel: p.matte_channel,
        matte_invert: p.matte_invert,
        anchor: p.shutter_anchor() as f32,
    }
}

pub(super) fn matte(
    layer: &Layer,
    slot: impl Fn(&EffectInstance, &str) -> Option<DofInputDraw>,
) -> LayerInputDraw {
    let Some(e) = layer.effects.iter().find(|e| {
        e.enabled
            && e.effect.namespace == EffectNamespace::Builtin
            && e.effect.match_name == "accumulation_mb"
    }) else {
        return LayerInputDraw::Absent;
    };
    if e.layer_ref(MATTE_PARAM) == Some(layer.id) {
        return LayerInputDraw::ThisLayer;
    }
    slot(e, MATTE_PARAM).map_or(LayerInputDraw::Absent, LayerInputDraw::Layer)
}
