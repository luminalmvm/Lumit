use super::*;
use rayon::prelude::*;

const SHUTTER_RUN: usize = 16384;

pub(super) fn own_shutter_average(
    layer: &lumit_core::model::Layer,
    lp: &CompLayerPixels,
    lt: f64,
) -> Arc<Vec<u8>> {
    let _on = lumit_core::expression::OnLayer::of(layer, lt);
    let offsets = match lumit_core::fx::temporal::stack_accumulation_mb(
        &layer.effects,
        layer.switches.fx,
        lt,
    ) {
        Some(p) if !layer.is_adjustment() => (p.sample_offsets(), p.mix),
        _ => return Arc::clone(&lp.rgba),
    };
    let (offsets, mix) = offsets;
    if offsets.is_empty() {
        return Arc::clone(&lp.rgba);
    }
    if lp.format != lumit_media::decode::PixelFormat::Srgb8 {
        return wide_average(lp, &offsets, mix);
    }
    let n = lp.rgba.len();
    let mut moments: Vec<(&[u8], u32)> = Vec::new();
    for bits in offsets.iter().map(|off| off.to_bits()) {
        let moment = match lp.shutter.iter().find(|(o, _)| o.to_bits() == bits) {
            Some((_, None)) => continue,
            Some((_, Some(m))) if m.rgba.len() == n => m.rgba.as_slice(),
            _ => lp.rgba.as_slice(),
        };
        match moments.iter_mut().find(|(m, _)| std::ptr::eq(*m, moment)) {
            Some((_, times)) => *times += 1,
            None => moments.push((moment, 1)),
        }
    }
    let count = offsets.len() as u32;
    let solid = |m: &[u8]| {
        m.par_chunks(SHUTTER_RUN)
            .all(|m| m[3..].iter().step_by(4).all(|a| *a == u8::MAX))
    };
    if moments.iter().map(|(_, times)| times).sum::<u32>() != count
        || !solid(&lp.rgba)
        || !moments.iter().all(|(m, _)| solid(m))
    {
        return wide_average(lp, &offsets, mix);
    }
    let mean: Vec<u8> = (0..=255 * count)
        .map(|s| ((s + count / 2) / count) as u8)
        .collect();
    let mut average = vec![0u8; n];
    average
        .par_chunks_mut(SHUTTER_RUN)
        .enumerate()
        .for_each(|(k, out)| {
            let from = k * SHUTTER_RUN;
            let mut sum = [0u32; SHUTTER_RUN];
            for (moment, times) in &moments {
                for (s, &b) in sum.iter_mut().zip(&moment[from..from + out.len()]) {
                    *s += u32::from(b) * times;
                }
            }
            for (out, s) in out.iter_mut().zip(sum) {
                *out = mean.get(s as usize).copied().unwrap_or(u8::MAX);
            }
        });
    Arc::new(if mix >= 1.0 {
        average
    } else {
        lumit_core::pixels::blend_rgba(&lp.rgba, &average, mix as f32)
    })
}

fn wide_average(lp: &CompLayerPixels, offsets: &[f64], mix: f64) -> Arc<Vec<u8>> {
    use lumit_media::decode::PixelFormat;
    let format = lp.format;
    let bytes = format.bytes_per_px() / 4;
    let read = |v: &[u8]| match format {
        PixelFormat::Srgb8 => f32::from(v[0]),
        PixelFormat::Srgb16 => f32::from(u16::from_le_bytes([v[0], v[1]])),
        PixelFormat::LinearF32 => f32::from_le_bytes([v[0], v[1], v[2], v[3]]),
    };
    let write = |v: &mut [u8], value: f32| match format {
        PixelFormat::Srgb8 => v[0] = value.round() as u8,
        PixelFormat::Srgb16 => v.copy_from_slice(&(value.round() as u16).to_le_bytes()),
        PixelFormat::LinearF32 => v.copy_from_slice(&value.to_le_bytes()),
    };
    let mix = mix.clamp(0.0, 1.0) as f32;
    let count = offsets.len() as f32;
    let mut moments: Vec<(&[u8], f32)> = offsets
        .iter()
        .filter_map(|off| {
            match lp
                .shutter
                .iter()
                .find(|(o, _)| o.to_bits() == off.to_bits())
            {
                Some((_, None)) => None,
                Some((_, Some(m))) if m.format == format && m.rgba.len() == lp.rgba.len() => {
                    Some((m.rgba.as_slice(), mix))
                }
                _ => Some((lp.rgba.as_slice(), mix)),
            }
        })
        .collect();
    if mix < 1.0 {
        moments.push((lp.rgba.as_slice(), (1.0 - mix) * count));
    }
    const RUN: usize = 1024;
    let mut out = vec![0u8; lp.rgba.len()];
    let run = |(i, dst): (usize, &mut [u8])| {
        let start = i * bytes * 4 * RUN;
        let mut sum = [[0.0f32; 4]; RUN];
        for (moment, weight) in &moments {
            let src = &moment[start..start + dst.len()];
            for (sum, px) in sum.iter_mut().zip(src.chunks_exact(bytes * 4)) {
                let alpha = read(&px[bytes * 3..]) * weight;
                for (s, v) in sum.iter_mut().zip(px.chunks_exact(bytes).take(3)) {
                    *s += read(v) * alpha;
                }
                sum[3] += alpha;
            }
        }
        for (px, sum) in dst.chunks_exact_mut(bytes * 4).zip(&sum) {
            let [colour @ .., alpha] = sum;
            if *alpha > 0.0 {
                for (v, c) in px.chunks_exact_mut(bytes).zip(colour) {
                    write(v, c / alpha);
                }
                write(&mut px[bytes * 3..], alpha / count);
            }
        }
    };
    out.par_chunks_mut(bytes * 4 * RUN)
        .enumerate()
        .for_each(run);
    Arc::new(out)
}

pub(super) fn mask_over(
    layer: &lumit_core::model::Layer,
    (w, h): (u32, u32),
    lt: f64,
) -> Option<(crate::draw::Bytes, u32, u32)> {
    (!layer.masks.is_empty()).then(|| super::kept_raster::coverage(&layer.masks, (w, h), lt))
}

/// The neighbour below-stacks a temporal effect on an **adjustment** layer
/// reads (docs/08 §3.2), empty when the layer carries no such effect.
///
/// An adjustment layer's picture is the composite of everything below it, which
/// the decode worker never sees — so Motion blur and Datamosh on one were
/// a silent passthrough, on exactly the layer docs/08 §3.2 calls the most common
/// place to put the effect. The answer is the one the temporal re-renders
/// already use: build the below-stack again at the neighbour time through the
/// shared `below_draws_at`, so preview and export measure the identical pair.
/// `idx` is the layer's document index, so the below-set is
/// `comp.layers[idx + 1..]`.
///
/// One entry per offset the stack asked for, in ascending order — Fast motion
/// blur's `+1` and Datamosh's `-1` are different measurements, and each consumer
/// gets its own. An Echo or a plugin that only reads the neighbour picture
/// gets its entry with no measurement asked for.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn adjustment_flow_below(
    doc: &Arc<lumit_core::model::Document>,
    comp: &lumit_core::model::Composition,
    layer: &lumit_core::model::Layer,
    idx: usize,
    t_comp: f64,
    frame_t: f64,
    pixels_by_layer: &std::collections::HashMap<uuid::Uuid, &CompLayerPixels>,
    visited: &mut Vec<uuid::Uuid>,
    clone: ((u32, u32), Option<lumit_core::group::retime::On>, f32),
    keys: Option<&dyn crate::cache::NestedKeyer>,
) -> Vec<(
    i32,
    Vec<CompLayerDraw>,
    Option<lumit_core::model::CameraPose>,
    Vec<(i32, lumit_core::fx::temporal::FlowWant)>,
)> {
    // The comp's own frame interval: the shutter this effect smears over is a
    // frame of the render, not a frame of some source nobody here has.
    let dt = 1.0 / comp.frame_rate.fps().max(1.0);
    let lt = lumit_core::group::retime::GroupClocks::new(comp).local_time(layer, t_comp);
    let below = &comp.layers[idx + 1..];
    let crosses = |o| {
        lumit_core::fx::temporal::cut_between(
            below,
            t_comp,
            lumit_core::time::frames_on(t_comp, o, dt),
        )
    };
    let mut offsets = crate::plan::rebuild_offsets(layer, lt, dt, crosses);
    let at = |o| lumit_core::time::frames_on(t_comp, o, dt);
    repeats::below(doc, &mut offsets, keys, comp, idx, at);
    offsets
        .into_iter()
        .map(|(offset, measure)| {
            let (draws, camera) = below_draws_cloned(
                doc,
                comp,
                below,
                lumit_core::time::frames_on(t_comp, offset, dt),
                frame_t,
                None,
                pixels_by_layer,
                visited,
                clone,
                keys,
                false,
            );
            (offset, draws, camera, measure)
        })
        .collect()
}

/// The decoded pixels a rebuild of `comp` at `t_comp` draws from, when that
/// is another moment than the frame's own `frame_t`: each clip the planner
/// fetched at that moment ([`CompLayerPixels::shutter`]) stands in for its
/// frame-time picture. `None` on an ordinary build, and when no clip here has
/// the moment, so the caller's map is used as it is and nothing is copied.
///
/// A clip with no picture for the moment (a dropped decode) keeps its
/// frame-time pixels, which is what every rebuild used to draw. A Sequence
/// layer in a gap at the moment is left out, so it draws nothing.
pub(super) fn pixels_at_moment<'a>(
    doc: &lumit_core::model::Document,
    comp: &lumit_core::model::Composition,
    (t_comp, frame_t): (f64, f64),
    pixels_by_layer: &std::collections::HashMap<uuid::Uuid, &'a CompLayerPixels>,
    clocks: &lumit_core::group::retime::GroupClocks<'_>,
    on: Option<lumit_core::group::retime::On>,
) -> Option<std::collections::HashMap<uuid::Uuid, &'a CompLayerPixels>> {
    if on.is_none() && t_comp.to_bits() == frame_t.to_bits() {
        return None;
    }
    let tag = on.map_or(0.0, |on| on.tag);
    let dt = 1.0 / comp.frame_rate.fps().max(1.0);
    let mut out = None;
    // What this comp's clips are filed under: its layers, or the boxes of
    // its node graph and of the graphs in it, whose Reads are keyed by box.
    let mut boxes = Vec::new();
    graph_boxes::comp_boxes(doc, comp, &mut Vec::new(), &mut boxes);
    for (id, dt) in comp.layers.iter().map(|l| (l.id, dt)).chain(boxes) {
        let offset = tag + crate::plan::moment_offset(t_comp, frame_t, dt);
        let Some(lp) = pixels_by_layer.get(&id).copied() else {
            continue;
        };
        if let Some((_, moment)) = lp
            .shutter
            .iter()
            .find(|(o, _)| o.to_bits() == offset.to_bits())
        {
            let out = out.get_or_insert_with(|| pixels_by_layer.clone());
            match moment {
                Some(moment) => out.insert(id, &**moment),
                None => out.remove(&id),
            };
        }
    }
    // A graph a layer applies files its clips under its own boxes too, and
    // runs on that layer's clock. The planner fetched them by the offset on
    // that clock in frames of the graph's own comp, so that is the offset
    // they are looked up by.
    for layer in &comp.layers {
        let mut boxes = Vec::new();
        graph_boxes::applied_boxes(doc, &layer.effects, &mut Vec::new(), &mut boxes);
        for (id, graph_dt) in boxes {
            let offset = crate::plan::moment_offset(
                clocks.local_time(layer, t_comp),
                clocks.local_time(layer, frame_t),
                graph_dt,
            );
            // A box with a choice of pixels is settled on its host's clock
            // ([`crate::placed::pixels_on_clock`]).
            let lp = pixels_by_layer
                .get(&id)
                .filter(|lp| lp.elsewhere.is_empty());
            let moment = lp.and_then(|lp| {
                lp.shutter
                    .iter()
                    .find(|(o, _)| o.to_bits() == offset.to_bits())
            });
            if let Some((_, moment)) = moment {
                let out = out.get_or_insert_with(|| pixels_by_layer.clone());
                match moment {
                    Some(moment) => out.insert(id, &**moment),
                    None => out.remove(&id),
                };
            }
        }
    }
    out
}

/// Whether a layer's own effects come out the same in a rebuild at another
/// moment as in that moment's own frame.
///
/// A rebuild gives a stack no neighbour frames and no flow, and holds an
/// effect that is not sampled in time at the frame's own time. A stack that
/// asks for none of those is the same either way.
pub(super) fn plain_stack(layer: &lumit_core::model::Layer, lt: f64) -> bool {
    let _on = lumit_core::expression::OnLayer::of(layer, lt);
    let fx_on = layer.switches.fx;
    let fx = &layer.effects;
    fx.iter().chain(&layer.styles).all(|e| e.sample_temporally)
        && !lumit_core::fx::temporal::stack_is_temporal(fx, fx_on)
        && lumit_core::fx::temporal::stack_flow_neighbours(fx, fx_on).is_empty()
        && lumit_core::fx::temporal::stack_posterize(fx, fx_on, lt).is_none()
        && lumit_core::fx::temporal::stack_accumulation_mb(fx, fx_on, lt).is_none()
        && fx.iter().all(|e| {
            !matches!(
                e.effect.match_name.as_str(),
                "clone_to_points" | "node_graph"
            )
        })
}

fn shows_other_moments(layer: &lumit_core::model::Layer) -> bool {
    layer.switches.fx
        && layer.effects.iter().filter(|e| e.enabled).any(|e| {
            let name = e.effect.match_name.as_str();
            matches!(name, "clone_to_points" | "particulate")
                || lumit_core::fx::catalogue::BUILTIN_DEFS
                    .get(name)
                    .is_some_and(|def| def.shows_own_moments())
        })
}

/// Whether `comp`, built again at `t` inside a frame whose own time in it is
/// `frame_t`, is pixel for pixel the picture its own frame at `t` shows.
///
/// That is what lets a rebuild's Precomp keep its frame's name. It answers
/// yes only for what is known to be the same. Every layer the walk draws at
/// `t`, or holds pixels for, is footage the planner fetched at that moment
/// and picks one whole frame of, another such comp, or a kind with no decoded
/// picture at all, and none carries a stack a rebuild treats differently
/// ([`plain_stack`]). Anything else is a no, and the Precomp is built
/// unnamed as it always was.
pub(super) fn rebuilt_as_itself(
    doc: &lumit_core::model::Document,
    comp: &lumit_core::model::Composition,
    t: f64,
    frame_t: f64,
    pixels_by_layer: &std::collections::HashMap<uuid::Uuid, &CompLayerPixels>,
    (depth, shown_apart): (u32, bool),
) -> bool {
    use lumit_core::model::LayerKind;
    // A node graph files its clips under its own boxes, a group's effects
    // are a stack nobody asked about here, and a cycle has no answer. None is
    // worth following.
    if comp.graph.is_some()
        || comp
            .groups
            .iter()
            .any(|g| !g.effects.is_empty() || lumit_core::group::retime::active(g))
        || depth > 8
    {
        return false;
    }
    let dt = 1.0 / comp.frame_rate.fps().max(1.0);
    let offset = crate::plan::moment_offset(t, frame_t, dt);
    let any_solo = lumit_core::model::any_picture_solo(comp);
    let occluder = lumit_core::occlusion::occluder_index(doc, comp, t);
    let shown_apart = shown_apart || comp.layers.iter().any(shows_other_moments);
    comp.layers.iter().enumerate().all(|(idx, layer)| {
        let in_span = t >= layer.in_point.0.to_f64() && t < layer.out_point.0.to_f64();
        if layer.audio_only || !(in_span || shown_apart) {
            return true;
        }
        let drawn = layer.switches.visible
            && !layer.graph.out_unwired
            && !(any_solo && !layer.switches.solo)
            && !occluder.is_some_and(|o| idx > o);
        let fetched = pixels_by_layer
            .get(&layer.id)
            .map(|lp| lp.placed_at(t, frame_t));
        // Not drawn and nothing fetched for it: no layer reads it either, so
        // it is nothing in both.
        if !shown_apart
            && !drawn
            && fetched.is_none()
            && !matches!(layer.kind, LayerKind::Precomp { .. })
        {
            return true;
        }
        let lt = lumit_core::time::layer_time(t, layer.start_offset.0);
        if !plain_stack(layer, lt) {
            return false;
        }
        if layer.is_adjustment() || backdrop_fx(layer) {
            return true;
        }
        match &layer.kind {
            // The moment's picture is one whole source frame. The frame's own
            // is too only when nothing blends or synthesises between two.
            LayerKind::Footage { .. } if shown_apart => false,
            LayerKind::Footage { .. } => fetched.is_some_and(|lp| {
                offset == 0.0
                    || (matches!(
                        layer.interpolation,
                        lumit_core::retime::Interpolation::Nearest
                    ) && lp
                        .shutter
                        .iter()
                        .any(|(o, moment)| o.to_bits() == offset.to_bits() && moment.is_some()))
            }),
            // Spliced into its parent, a collapsed one is walked with no
            // cull, which is another set of questions than these.
            LayerKind::Precomp { comp: id } => doc.comp(*id).is_some_and(|nested| {
                let frame_lt = lumit_core::time::layer_time(frame_t, layer.start_offset.0);
                let fps = comp.frame_rate.fps();
                lumit_core::precomp_flow::pair(layer, nested, lt, fps).is_none()
                    && !matches!(
                        lumit_core::model::collapse_state(doc, comp, layer, lt),
                        lumit_core::model::CollapseState::Active
                    )
                    && rebuilt_as_itself(
                        doc,
                        nested,
                        lumit_core::model::nested_source_time(layer, nested, lt),
                        lumit_core::model::nested_source_time(layer, nested, frame_lt),
                        pixels_by_layer,
                        (depth + 1, shown_apart),
                    )
            }),
            LayerKind::Solid { .. }
            | LayerKind::Text { .. }
            | LayerKind::Shape { .. }
            | LayerKind::Adjustment
            | LayerKind::Null
            | LayerKind::Camera { .. }
            | LayerKind::Light { .. }
            | LayerKind::Model { .. }
            | LayerKind::Mesh { .. } => true,
            LayerKind::Sequence { .. } => false,
        }
    })
}

/// `pixels_by_layer` without the Sequence layers of `comp` that are in a gap
/// at the frame's own time. The planner fetches such a layer for the clip it
/// shows at another moment, and files the frame's own moment as a gap
/// ([`crate::decode::Cut::Moment`]). `None` when there are none, which is
/// nearly always, so nothing is copied.
pub(super) fn without_gaps<'a>(
    comp: &lumit_core::model::Composition,
    pixels_by_layer: &std::collections::HashMap<uuid::Uuid, &'a CompLayerPixels>,
) -> Option<std::collections::HashMap<uuid::Uuid, &'a CompLayerPixels>> {
    let mut out = None;
    for layer in &comp.layers {
        let in_gap = pixels_by_layer.get(&layer.id).is_some_and(|lp| {
            let mut moments = lp.shutter.iter();
            moments.any(|(offset, clip)| *offset == 0.0 && clip.is_none())
        });
        if in_gap {
            let out = out.get_or_insert_with(|| pixels_by_layer.clone());
            out.remove(&layer.id);
        }
    }
    out
}

/// Drop the neighbour frames and flow field a temporal effect reads, recursing
/// into nested-comp draws — so a held/sub-frame re-render treats echo, flow
/// motion blur and datamosh as stills and the preview matches export, which
/// carries no such decode for the re-render (docs/impl/temporal-rerender.md
/// Traps). Spatial effects (blur, glow, colour, transform) are untouched, so a
/// posterised or motion-blurred scene still holds its full spatial animation.
pub(super) fn strip_temporal_inputs(draws: &mut [CompLayerDraw]) {
    for d in draws.iter_mut() {
        d.neighbours = Vec::new();
        d.flow_fields = Vec::new();
        // The composite measurement (§3.2) is temporal too. A walk that is a
        // rebuild never builds one (`Walk::rebuild`), which is what bounds the
        // work. This is for a draw that came from anywhere else.
        d.flow_below = Vec::new();
        if let DrawSource::Nested { draws: inner, .. } = &mut d.source {
            strip_temporal_inputs(inner);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use lumit_media::decode::PixelFormat;

    fn shown(px: [u8; 4]) -> CompLayerPixels {
        CompLayerPixels {
            layer: uuid::Uuid::nil(),
            at: 0.0,
            elsewhere: Vec::new(),
            width: 1,
            height: 1,
            rgba: Arc::new(px.to_vec()),
            format: PixelFormat::Srgb8,
            natural_w: 1,
            natural_h: 1,
            temporal: Vec::new(),
            flow_fields: Vec::new(),
            shutter: Vec::new(),
            source_key: 0,
            source_frame: 0,
            blend: None,
        }
    }

    #[test]
    fn a_soloed_sound_hides_no_layer_from_a_rebuild() {
        use crate::build::render_below_at_tests::{comp_with, text_layer};
        let mut held = text_layer(0.0);
        held.effects = vec![lumit_core::fx::builtins::instantiate("posterize_time").unwrap()];
        let mut music = text_layer(0.0);
        music.audio_only = true;
        let doc = lumit_core::model::Document::new();
        let mut comp = comp_with(30, vec![held, music]);
        for solo in [false, true] {
            comp.layers[1].switches.solo = solo;
            let itself = rebuilt_as_itself(&doc, &comp, 0.5, 0.5, &Default::default(), (0, false));
            assert!(!itself, "solo {solo}");
        }
    }

    #[test]
    fn a_clear_moment_thins_a_cut_out_without_darkening_it() {
        let red = [255, 0, 0, 255];
        let mut mb = lumit_core::fx::builtins::instantiate("accumulation_mb").unwrap();
        mb.params
            .iter_mut()
            .find(|p| p.id == "samples")
            .unwrap()
            .value = lumit_core::model::EffectValue::Float(lumit_core::anim::Property::fixed(2.0));
        let mut layer = crate::build::render_below_at_tests::text_layer(0.0);
        layer.effects = vec![mb];
        let offsets = lumit_core::fx::temporal::stack_accumulation_mb(&layer.effects, true, 0.0)
            .unwrap()
            .sample_offsets();
        assert_eq!(offsets.len(), 2);
        for clear in [Some(Box::new(shown([0; 4]))), None] {
            let mut lp = shown(red);
            lp.shutter = vec![
                (offsets[0], Some(Box::new(shown(red)))),
                (offsets[1], clear),
            ];
            assert_eq!(*own_shutter_average(&layer, &lp, 0.0), [255, 0, 0, 128]);
        }
    }
}
