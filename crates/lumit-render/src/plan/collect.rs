use super::outside::{faded_out, outside_frame};
use super::*;
use lumit_core::fx::temporal::{shutter::Open, Hold};
use lumit_core::group::retime::Moment;

pub(super) fn walk(
    ctx: &PlanContext<'_>,
    comp: &Composition,
    t: f64,
    moments: &[f64],
    jobs: &mut Vec<CompJob>,
    visited: &mut Vec<Uuid>,
    spliced: bool,
) {
    if !ctx.media.needs_decode(ctx.doc, comp) {
        return;
    }
    let PlanContext {
        doc,
        shared,
        quality,
        probes,
        held,
        ..
    } = *ctx;
    crate::audio_tap::lend();
    let _on = lumit_core::expression::OnLayer::at(
        shared.map_or_else(
            || lumit_core::model::timed_context(comp, t),
            |doc| lumit_core::model::comp_context(doc, comp, t),
        ),
        t,
    );
    let shown_size = lumit_core::shown_size::ShownSize::new(doc);
    let seen = shared
        .filter(|_| held.is_some() || ctx.shaders.is_some())
        .map(|shared| {
            ctx.seen_through.filter(|_| spliced).unwrap_or_else(|| {
                crate::build::raster_scale::Seen::own(
                    crate::track::camera_pose(shared, comp, t),
                    comp,
                )
                .magnified(ctx.magnified)
            })
        });
    let clocks = lumit_core::group::retime::GroupClocks::new(comp);
    let in_span = |l: &lumit_core::model::Layer| clocks.in_span(l, t);
    // Occlusion cull (docs/06 §1.1): the layers under a full-frame
    // opaque layer are never seen, so their footage is never decoded. The
    // predicate refuses whenever anything above could reach a layer below,
    // so nothing a wanted layer references is ever culled.
    let occluder = (!spliced)
        .then(|| lumit_core::occlusion::occluder_index(doc, comp, t))
        .flatten();
    // Solo / isolate: while a layer that *draws* is soloed, only
    // soloed layers reach the picture — so only they are worth decoding. The
    // same question the draw builder, the frame key and the occlusion cull all
    // ask, asked here too, on the rule the occlusion comment above states: a
    // layer that cannot be seen is a layer that is never decoded.
    let any_solo = lumit_core::model::any_picture_solo(comp);
    let drawn = |idx: usize, l: &lumit_core::model::Layer| {
        !occluder.is_some_and(|o| idx > o)
            && !l.audio_only
            && l.switches.visible
            && in_span(l)
            && !(any_solo && !l.switches.solo)
    };
    // The other moments a Clone to points or a held projection shows a layer
    // at, as the layer and the comp time. It is the list the builder renders,
    // asked of the same code, so its footage is fetched at every one of them.
    // Gathered before the walk, which plans the graphs a layer applies too.
    let mut tagged = graph_time::Tagged {
        between: ctx.between.to_vec(),
        ahead: ctx.ahead.to_vec(),
    };
    let mut clone_moments: Vec<(Uuid, Moment)> = comp
        .layers
        .iter()
        .enumerate()
        .filter(|(idx, l)| drawn(*idx, l))
        .flat_map(|(_, l)| moments::shown_by(l, doc, comp, &clocks, t))
        .collect();
    for (_, l) in comp.layers.iter().enumerate().filter(|(i, l)| drawn(*i, l)) {
        let times = (t, moments);
        let read = graph_time::read_elsewhen(ctx, comp, &clocks, l, times, &mut tagged);
        clone_moments.extend(read);
    }
    let comp_dt = comp.frame_seconds();
    // The times each layer is built again at: the ones this comp was handed,
    // and for a layer under an adjustment with a temporal stack, that
    // adjustment's neighbours. The builder rebuilds the layers below at the
    // same times (`adjustment_flow_below`). Empty everywhere in an ordinary
    // comp.
    let mut rebuilt: Vec<Moment> = moments.iter().copied().map(Moment::plain).collect();
    let mut flat = !spliced
        && moments.is_empty()
        && comp.blending == lumit_core::model::blending::CompBlending::Linear
        && !comp.groups.iter().any(lumit_core::group::header_live);
    let mut layer_moments = Vec::with_capacity(comp.layers.len());
    let mut under = Vec::with_capacity(comp.layers.len());
    let mut hosted_on: Vec<Vec<Moment>> = Vec::with_capacity(comp.layers.len());
    for (idx, l) in comp.layers.iter().enumerate() {
        under.push(rebuilt.len());
        hosted_on.push(Vec::new());
        let worn = lumit_core::grade::groups::worn_at(doc, l, clocks.local_time(l, t));
        let dressed = worn.as_ref().unwrap_or(l);
        flat &= !(l.is_3d() || l.switches.collapse || l.is_adjustment());
        // And the moments a Clone to points shows this layer at, and the ones
        // an effect on it shows its own input at, which on an adjustment
        // layer are the layers' below.
        let cloned = clone_moments.iter().filter(|(id, _)| *id == l.id);
        // At the frame and at each moment an adjustment above builds this
        // layer again at, as that rebuild draws the layer's own moments too.
        let own: Vec<Moment> = if l.switches.visible && !l.audio_only {
            let at = std::iter::once(Moment::plain(t)).chain(rebuilt.iter().copied());
            let hosted = graph_time::hosted(ctx, comp, &clocks, l, (at.clone(), t));
            tagged.extend(hosted.tagged);
            if !l.is_adjustment() {
                hosted_on[idx].clone_from(&hosted.own);
            }
            let own = |at| lumit_core::fx::moments::own_moments_at(doc, comp, &clocks, l, &at, t);
            at.flat_map(own).chain(hosted.own).collect()
        } else {
            Vec::new()
        };
        layer_moments.push(
            rebuilt
                .iter()
                .copied()
                .chain(cloned.map(|(_, at)| *at))
                .chain(own.iter().copied().filter(|_| !l.is_adjustment()))
                // And the earlier frames an Echo that follows this layer's
                // motion builds it again at.
                .chain(if l.switches.visible && !l.audio_only {
                    lumit_core::fx::follow::times(doc, comp, &clocks, dressed, t, t)
                } else {
                    Vec::new()
                })
                .collect::<Vec<Moment>>(),
        );
        if l.is_adjustment() {
            rebuilt.extend(own);
        } else if l.switches.visible && !l.audio_only {
            let ahead = &mut tagged.ahead;
            ahead.extend(lumit_core::fx::follow::measured_times(
                doc, comp, &clocks, dressed, t,
            ));
        }
        if l.is_adjustment()
            && l.switches.visible
            && !l.graph.out_unwired
            && in_span(l)
            && !(any_solo && !l.switches.solo)
        {
            let lt = clocks.local_time(l, t);
            let below = &comp.layers[idx + 1..];
            let crosses = |o| {
                lumit_core::fx::temporal::cut_between(
                    below,
                    t,
                    lumit_core::time::frames_on(t, o, comp_dt),
                )
            };
            let offsets = rebuild_offsets(dressed, lt, comp_dt, crosses);
            let at = |o: &(i32, _)| Moment::plain(lumit_core::time::frames_on(t, o.0, comp_dt));
            let measured = offsets.iter().filter(|o| ahead::measures(o));
            tagged.ahead.extend(measured.map(at));
            rebuilt.extend(offsets.iter().map(at));
        }
    }
    // Posterize Time (docs/08 §3.25, FX-1): a layer covered by a live
    // Posterize decodes its source at the held grid time, the decode twin of
    // the held re-render the draw builder performs, and one only a held
    // projection reads at the frame it holds. `sample_times[idx]` is the comp
    // time for `comp.layers[idx]`, `t` for every layer in an ordinary comp.
    let sampled = lumit_core::fx::temporal::posterize_sample_times(comp, &clocks, t);
    let sample_times = sampled.iter().map(|s| s.time).collect();
    let sample_times = lumit_core::model_material::with_held_frames(comp, sample_times, t);
    // Accumulation motion blur (docs/08 §3.26): the sub-frame moments each
    // layer's footage is wanted at by the adjustments above it, in comp
    // frames. Empty everywhere in an ordinary comp.
    let mut opened = lumit_core::fx::temporal::shutter::opened(doc, comp, &clocks, t);
    for (idx, &at) in sample_times.iter().enumerate() {
        if at != sampled[idx].time {
            for open in &mut opened[idx] {
                *open = Open::plain(comp, &clocks, &comp.layers[idx], at, open.offset);
            }
        }
    }
    let under: Vec<_> = under.iter().map(|&count| &rebuilt[..count]).collect();
    let shown = (&sample_times[..], &opened[..], &under[..]);
    let mut across = moments::read_across(doc, comp, &clocks, t, shown);
    let held = (&sample_times[..], &opened[..]);
    graph_time::under_adjustments(ctx, comp, &clocks, t, held, (&mut across, &mut tagged));
    for (into, across) in layer_moments.iter_mut().zip(&across) {
        into.extend(across);
    }
    let ctx = &PlanContext {
        between: &tagged.between,
        ahead: &tagged.ahead,
        ..*ctx
    };
    for (idx, l) in comp.layers.iter().enumerate() {
        if !lumit_core::occlusion::shown(comp, l) || occluder.is_some_and(|o| idx > o) {
            continue;
        }
        let drawn = opened[idx].iter().map(|open| open.time);
        let drawn = [t, sample_times[idx]].into_iter().chain(drawn);
        let rebuilt = [under[idx], &across[idx], &hosted_on[idx]];
        let drawn = drawn
            .map(Moment::plain)
            .chain(rebuilt.into_iter().flatten().copied());
        cells::plan(ctx, (comp, &clocks), l, drawn, jobs, visited);
    }
    // A layer out of its span now may be in it at one of those moments: a
    // clone at a moment a stamp shows, or the next shot on the frame before a
    // cut, which is the neighbour a temporal effect above the two reads. It
    // is planned all the same, or that neighbour is drawn without it.
    let moment_in_span = |idx: usize, l: &lumit_core::model::Layer| {
        clocks.in_span(l, sample_times[idx])
            || opened[idx].iter().any(|open| clocks.in_span(l, open.time))
            || layer_moments[idx].iter().any(|at| clocks.in_span_at(l, at))
    };
    // Those moments on a layer's own clock, which is the clock a graph it
    // applies runs on.
    let hosts = graph_time::Hosts {
        comp,
        clocks: &clocks,
        t,
        stepped: &sample_times,
        opened: &opened,
        moments: &layer_moments,
    };
    let inputs = inputs::collect(
        doc,
        &hosts,
        &sampled,
        [comp.environment_source(t), comp.environment_backdrop(t)],
        |idx, l| {
            !occluder.is_some_and(|o| idx > o)
                && l.switches.visible
                && !(any_solo && !l.switches.solo)
        },
        |idx, l| in_span(l) || moment_in_span(idx, l),
        |idx, l, e, lt| hosts.on_layer(ctx, (idx, l), e, lt, jobs, visited),
    );
    // **And the same effect on a live group's header** (docs/impl/
    // group-effects.md §2): the header's stack runs on the members' composite,
    // so a graph on it reads footage the layer walk above never sees. The
    // group's clock is the comp's, since a header carries no start offset.
    for group in comp
        .groups
        .iter()
        .filter(|g| lumit_core::group::header_live(g))
    {
        hosts.on_group(ctx, group, jobs, visited);
    }
    let any_hold = sampled.iter().any(|s| s.hold.is_some());
    let from_pixels = PlanContext { held: None, ..*ctx };
    let filed = ctx.filed.unwrap_or(t);
    for (idx, layer) in comp.layers.iter().enumerate() {
        let input = &inputs[idx];
        if !input.decode {
            continue;
        }
        let held = sampled[idx].hold.is_some() || sample_times[idx] != t;
        let read = any_hold && input.referenced;
        let ctx = if held || read { &from_pixels } else { ctx };
        let at = sample_times[idx];
        let lt = sampled[idx].local_near(&clocks, layer, at, 0.0);
        let placement = input.picture;
        let layer = input.effective.as_deref().unwrap_or(layer);
        let mut others = match at == t {
            true => layer_moments[idx].clone(),
            false => across[idx].clone(),
        };
        let above = (at != t && sampled[idx].hold == Some(Hold::Above)).then_some(at);
        moments::under_adjustments(
            &mut others,
            (doc, comp, &clocks),
            layer,
            (above, &opened[idx]),
            t,
        );
        if sampled[idx].hold == Some(Hold::Own) {
            others.extend(moments::under_hold(doc, comp, &clocks, layer, t));
        }
        if let Some(batch) = ctx
            .shaders
            .filter(|_| layer.switches.fx && !layer.effects.is_empty())
        {
            batch.add_effects(&layer.effects);
        }
        let then_filed = |m: &Moment| {
            (
                moment_filed(m, filed, comp_dt),
                clocks.local_time_at(layer, m),
            )
        };
        let needs_host = crate::build::needs_host_pixels(layer)
            || !opened[idx].is_empty()
                && lumit_core::fx::temporal::stack_accumulation_mb(
                    &layer.effects,
                    layer.switches.fx,
                    lt,
                )
                .is_some();
        let only_drawn = flat
            && !input.referenced
            && placement.is_none()
            && layer_moments[idx].is_empty()
            && opened[idx].is_empty()
            && sample_times[idx] == t;
        match lumit_core::sequence::placement::drawn_kind(layer, lt).as_ref() {
            // No footage source to decode (an adjustment layer processes
            // the composite below; solids/text/cameras rasterise elsewhere).
            LayerKind::Shape { contents }
                if sample_times[idx] == t
                    && in_span(layer)
                    && !lumit_core::reactions::shapes::drives(layer) =>
            {
                if let Some(((batch, seen), shared)) = ctx.shaders.zip(seen).zip(shared) {
                    batch.add_shape(shared, (comp, layer, contents), t, &seen);
                }
            }
            LayerKind::Solid { .. }
            | LayerKind::Text { .. }
            | LayerKind::Shape { .. }
            | LayerKind::Camera { .. }
            | LayerKind::Light { .. }
            | LayerKind::Model { .. }
            | LayerKind::Mesh { .. }
            | LayerKind::Adjustment
            | LayerKind::Null => {}
            LayerKind::Sequence { clips: own_clips } => {
                let LayerKind::Sequence { clips } = &comp.layers[idx].kind else {
                    continue;
                };
                let flow_neighbours =
                    lumit_core::fx::temporal::stack_flow_wants(&layer.effects, layer.switches.fx);
                let measured = lumit_core::comp_graph::time::layer_measures_motion(doc, layer);
                use lumit_core::retime::Interpolation;
                use lumit_core::sequence::{Clip, ClipSource, Shown};
                let row = &comp.layers[idx];
                let shared = layer.effects.iter().filter(|e| {
                    e.effect.match_name == "extract_channels"
                        && lumit_core::planes::sources::wearing(row, e.id).is_none()
                });
                let shared: Vec<_> = shared.cloned().collect();
                let extracted = |clip: &Clip| {
                    use lumit_core::fx::temporal::stack_extracted_channels as asked;
                    let on = row.switches.fx && clip.fx;
                    asked(&shared, layer.switches.fx).or_else(|| asked(&clip.effects, on))
                };
                // The job for one clip at layer time `lt`, alone (a clip
                // whose source is a comp has no job). `pick` stands in for
                // the clip's policy: Nearest is one real frame, as a neighbour
                // is picked, and Blend a shutter moment, flowed on a Flow clip.
                let footage_job = |clip: &Clip, lt: f64, pick: Option<&Interpolation>| {
                    let ClipSource::Footage(item) = clip.source else {
                        return None;
                    };
                    let st = clip.held_source_time(lt);
                    // The one proxy resolution point: which file this
                    // item's pixels come from, and the probe to believe about
                    // them (always the original's — see `effective_media`).
                    let (media, probe) = crate::source::effective_media(doc, probes, item)?;
                    let (fps, nat_w, nat_h, src_frames) = if probe.slates() {
                        let (w, h) = probe.slate_size(comp);
                        (1.0, w, h, 1)
                    } else {
                        probe.video()?
                    };
                    let interpolation = pick.unwrap_or(&clip.interpolation);
                    // Same engagement gate as a Footage layer; the
                    // clip's own retime supplies the speed.
                    let comp_fps = comp.drawn_rate().fps();
                    let flow = match (interpolation, &clip.interpolation) {
                        (Interpolation::Blend, Interpolation::Flow(p)) if pick.is_some() => {
                            Some(p.clone())
                        }
                        (Interpolation::Flow(p), _) => p
                            .engages(p.read_fps_at(lt, fps), comp_fps, clip.speed_at(lt))
                            .then(|| p.clone()),
                        _ => None,
                    };
                    let blend_on = matches!(interpolation, Interpolation::Blend) || flow.is_some();
                    let sample_fps = flow.as_ref().and_then(|p| p.input_fps_at(lt));
                    // Flow decodes natively, and so does a layer whose stack
                    // measures motion, as a Footage layer's does.
                    let target_width = if flow.is_some() || !flow_neighbours.is_empty() || measured
                    {
                        None
                    } else {
                        // Decode footage at shown size: the cache key asks the same in
                        // `Stamper::stamp_layer`.
                        let shown = quality
                            .shown_size
                            .then(|| shown_size.largest_scale(layer))
                            .flatten();
                        quality.target_width_shown(nat_w, shown)
                    };
                    let target_width = fit_texture(target_width, nat_w, nat_h);
                    let (source_frame, blend) =
                        lumit_core::pixels::frame_pick(st, fps, src_frames, blend_on, sample_fps);
                    Some(CompJob {
                        layer: layer.id,
                        needs_host: needs_host
                            || clip.puppet.is_some()
                            || !clip.paint.is_empty()
                            || crate::puppet::previewing(clip.id).is_some(),
                        at: t,
                        item,
                        source: media_source(doc, item, media),
                        source_frame,
                        target_width,
                        natural_w: nat_w,
                        natural_h: nat_h,
                        blend,
                        flow,
                        temporal: Vec::new(),
                        flow_neighbours: Vec::new(),
                        share: 1.0,
                        slate: probe.slates(),
                        channels: extracted(clip),
                        shutter: Vec::new(),
                        shutter_flow: None,
                        cuts: Vec::new(),
                    })
                };
                let plays_comp = |clip: &Clip| matches!(clip.source, ClipSource::Comp(_));
                // The job for what the layer shows at layer time `lt`
                // (`lumit_core::sequence::shown_at`). One whole clip is that
                // clip's job and nothing more. Inside a fade the job carries
                // its gain, and inside a dissolve the incoming clip's job
                // carries the gain and the outgoing clip's job under it.
                let shown_job = |shown: Shown<'_>, lt: f64, pick: Option<&Interpolation>| {
                    match shown {
                        Shown::Nothing => None,
                        Shown::One { clip, gain } => {
                            let mut job = footage_job(clip, lt, pick)?;
                            if gain < 1.0 {
                                job.cuts.push(Cut::Under(gain, None));
                            }
                            Some(job)
                        }
                        // A composition has no decoded picture to mix here,
                        // so a dissolve with one on either side is mixed
                        // where it is drawn, and the footage clip beside it
                        // is a plain job.
                        Shown::Two {
                            outgoing, incoming, ..
                        } if plays_comp(outgoing) || plays_comp(incoming) => {
                            footage_job(incoming, lt, pick)
                                .or_else(|| footage_job(outgoing, lt, pick))
                        }
                        Shown::Two {
                            outgoing, incoming, ..
                        } => {
                            let under = footage_job(outgoing, lt, pick);
                            // An incoming clip with no picture of its own
                            // leaves the outgoing one as it is.
                            let Some(mut job) = footage_job(incoming, lt, pick) else {
                                return under;
                            };
                            let one = pick.is_some();
                            job.cuts
                                .push(under_incoming((doc, layer), shown, one, under));
                            Some(job)
                        }
                    }
                };
                let shown_at = |lt| lumit_core::sequence::shown_at(clips, lt);
                let clip_job = |clips: &lumit_core::sequence::list::Clips,
                                lt: f64,
                                pick: Option<&Interpolation>| {
                    shown_job(lumit_core::sequence::shown_at(clips, lt), lt, pick)
                };
                let whole = Some(&Interpolation::Nearest);
                let mixed = Some(&Interpolation::Blend);
                let lt_of = |o: i32| clocks.local_step(layer, t, o, comp_dt);
                // The other moments it is drawn at: the shutter's, picked as Blend picks,
                // and those a temporal effect above rebuilds it at, unless Posterize-held.
                let pick = |o: &Open| if o.held { whole } else { mixed };
                let shutter = opened[idx].iter().map(|o| (o.offset, o.local, pick(o)));
                let at_moment = |m: &Moment| {
                    let at = clocks.local_time_at(layer, m);
                    let pick = if moments::mixes(ctx.between, m) {
                        mixed
                    } else {
                        whole
                    };
                    (moment_filed(m, filed, comp_dt), at, pick)
                };
                let mut moments: Vec<_> = shutter.chain(others.iter().map(at_moment)).collect();
                let shown = lumit_core::sequence::shown_at(clips, lt);
                let seen = lumit_core::grade::groups::worn_at(doc, &comp.layers[idx], lt);
                let seen = seen.as_ref().unwrap_or(&comp.layers[idx]);
                let drawn = !seen.is_adjustment() && crate::overlap::drawn(doc, seen, shown);
                let drawn_now = drawn && sample_times[idx] == t;
                let own = crate::overlap::neighbours(doc, seen, &clocks, t, comp_dt);
                let own: Vec<_> = own.into_iter().filter(|_| drawn_now).collect();
                let own_filed = |o: i32| clocks.filed_at(layer.id, t, o);
                moments.extend(own.iter().map(|&(o, _)| (own_filed(o), lt_of(o), whole)));
                let theirs = others.iter().filter(|m| ctx.ahead.contains(m));
                let theirs = theirs.map(then_filed);
                let ours = own.iter().filter(|o| ahead::measures(o));
                let ours = ours.map(|&(o, _)| (own_filed(o), lt_of(o)));
                let (ahead_at, ahead_lt): (Vec<f64>, Vec<f64>) = theirs.chain(ours).unzip();
                let apart = match shown {
                    Shown::Two {
                        outgoing, incoming, ..
                    } if drawn_now => [Some(outgoing), Some(incoming)],
                    _ => [None, None],
                };
                let own_of = |clip: &Clip| {
                    crate::overlap::own_neighbours(doc, seen, clip, &clocks, t, comp_dt)
                };
                let own_at = |clip: &Clip, all: bool| {
                    let own = apart.into_iter().flatten().filter(|c| c.id == clip.id);
                    let own = own.flat_map(own_of);
                    let own = own.filter(|o| all || ahead::measures(o));
                    own.map(|(o, _)| lt_of(o)).collect::<Vec<f64>>()
                };
                let placements = |shown| match shown {
                    Shown::Nothing => [None, None],
                    Shown::One { clip, .. } => [Some(clip), None],
                    Shown::Two {
                        outgoing, incoming, ..
                    } => [Some(outgoing), Some(incoming)],
                };
                let times_at: Vec<f64> = moments.iter().map(|&(_, at, _)| at).collect();
                let at_moments = times_at.iter().flat_map(|&at| placements(shown_at(at)));
                let mut planned = Vec::new();
                for clip in placements(shown).into_iter().chain(at_moments).flatten() {
                    if !planned.contains(&clip.id) {
                        planned.push(clip.id);
                        let at = [&times_at[..], &own_at(clip, true)].concat();
                        let ahead = [&ahead_lt[..], &own_at(clip, false)].concat();
                        let at = (&at[..], &ahead[..]);
                        let times = ((t, sample_times[idx], lt), &opened[idx][..]);
                        let filed = ctx.filed.or((sample_times[idx] != t).then_some(t));
                        let ctx = &PlanContext { filed, ..*ctx };
                        comp_clips::plan(ctx, comp, layer, clip, times, at, jobs, visited);
                    }
                }
                let mut live = shown_job(shown, lt, None);
                if let (Some(job), [Some(outgoing), Some(incoming)]) = (live.as_mut(), apart) {
                    let own = |job: &mut CompJob, clip: &Clip| {
                        let stack = lumit_core::sequence::transition::stack_of(doc, seen, clip);
                        job.flow_neighbours =
                            lumit_core::fx::temporal::stack_flow_wants(&stack, true);
                        for (o, _) in own_of(clip) {
                            let at = lt_of(o);
                            if let Some(n) = footage_job(clip, at, whole) {
                                let read = (o, n.source_frame);
                                let one = &vec![clip.clone()].into();
                                ahead::clip_neighbour(ctx, one, (lt, at), job, read);
                            }
                        }
                    };
                    let footage = matches!(incoming.source, ClipSource::Footage(_));
                    own(job, if footage { incoming } else { outgoing });
                    for cut in &mut job.cuts {
                        if let Cut::Moment(at, Some(under)) = cut {
                            if at.is_infinite() {
                                own(under, outgoing);
                            }
                        }
                    }
                }
                let in_gap = live.is_none();
                // A layer with no footage now may show a clip at one of those
                // moments, and a job is the only thing its pixels travel in. So
                // the first such clip stands as the job, and the frame's own
                // moment is filed as a gap, so the builder draws no footage here.
                let stand_in = || {
                    let mut moments = moments.iter().filter(|_| in_gap);
                    moments.find_map(|&(_, at, pick)| clip_job(clips, at, pick))
                };
                let Some(mut job) = live.or_else(stand_in) else {
                    continue;
                };
                if in_gap {
                    job.cuts.push(Cut::Moment(0.0, None));
                }
                // Neighbour frames for a temporal effect stack, as a Footage
                // layer's are, through whichever clip is live then. A clip of
                // this job's footage is one more frame of it, and any other
                // is a job of its own, as is one inside a fade or a dissolve.
                // A gap is no neighbour, and for Denoise nor is another clip.
                let other =
                    |at| lumit_core::fx::temporal::denoise_cut(&flow_neighbours, clips, lt, at);
                if !in_gap
                    && !drawn
                    && lumit_core::fx::temporal::stack_is_temporal(
                        &layer.effects,
                        layer.switches.fx,
                    )
                {
                    let _on = lumit_core::expression::OnLayer::of(layer, lt);
                    let window = lumit_core::fx::temporal::stack_temporal_window(
                        &layer.effects,
                        layer.switches.fx,
                        lt / comp_dt,
                        1.0 / comp_dt,
                    );
                    job.flow_neighbours = flow_neighbours.clone();
                    for o in window.into_iter().filter(|&o| o != 0) {
                        let at = lumit_core::time::frames_on(lt, o, comp_dt);
                        match clip_job(own_clips, at, whole) {
                            Some(n) if n.item == job.item && n.cuts.is_empty() && !other(at) => {
                                let read = (o, n.source_frame);
                                ahead::clip_neighbour(ctx, clips, (lt, at), &mut job, read);
                            }
                            Some(n) => job.cuts.push(Cut::Neighbour(o, n)),
                            None => {}
                        }
                    }
                }
                // And the layer at each of those moments: the clip live then,
                // or nothing in a gap.
                for &(offset, at, pick) in &moments {
                    let bits = offset.to_bits();
                    let filed = |c: &Cut| matches!(c, Cut::Moment(o, _) if o.to_bits() == bits);
                    if offset != 0.0 && !job.cuts.iter().any(filed) {
                        let ahead = ahead_at.iter().any(|o| o.to_bits() == bits);
                        let made = job.flow.is_some();
                        let pick = if ahead && made { mixed } else { pick };
                        let mut then = clip_job(clips, at, pick);
                        if let Some(then) = then.as_mut().filter(|_| ahead && !made) {
                            ahead::clip_moment(ctx, clips, (lt, at), then);
                        }
                        job.cuts.push(Cut::Moment(offset, then));
                    }
                }
                puppet_reference::clip_frame(&mut job, shown, layer, comp_dt, |clip, at| {
                    footage_job(clip, at, whole)
                });
                jobs.push(job);
            }
            LayerKind::Precomp { comp: nested_id } => {
                if lumit_core::nesting::stops(visited, nested_id)
                    || (only_drawn && faded_out(layer, lt))
                {
                    continue;
                }
                if let Some(nested) = doc.comp(*nested_id) {
                    // A copy of a graphics template is planned in the document
                    // its values make, so a picture it puts in the template is
                    // the one fetched.
                    let placed = shared.and_then(|shared| {
                        lumit_core::template::placed::for_layer(
                            shared,
                            comp,
                            layer,
                            lt,
                            sample_times[idx],
                            None,
                        )
                    });
                    let within = placed.as_ref().map(|placed| PlanContext {
                        doc: placed,
                        shared: Some(placed),
                        ..*ctx
                    });
                    let (ctx, doc, nested) = match (&within, &placed) {
                        (Some(within), Some(placed)) => {
                            (within, &**placed, placed.comp(*nested_id).unwrap_or(nested))
                        }
                        _ => (ctx, doc, nested),
                    };
                    if !ctx.media.needs_decode(doc, nested) {
                        continue;
                    }
                    let guided = input.referenced
                        && (nested.layers.iter()).any(|l| l.switches.guide && l.switches.visible);
                    let unsoloed = guided.then(|| {
                        let mut nested = nested.clone();
                        for layer in &mut nested.layers {
                            layer.switches.solo = false;
                        }
                        nested
                    });
                    let nested = unsoloed.as_ref().unwrap_or(nested);
                    // The Retime map (docs/impl/node-graph-comp.md §5.6): the
                    // moment of the nested comp this layer shows, which is the
                    // moment the builder evaluates and names. Equal to `lt`
                    // for a layer with no map.
                    let mut st = lumit_core::model::nested_source_time(layer, nested, lt);
                    // A held nested frame wants no decodes. Asked only
                    // where the builder will ask by the same name: at the live
                    // time (a Posterize-held layer is built at another time,
                    // by a walk with no keyer) and for a Precomp that is not
                    // collapsed (a collapsed one is spliced in, never named).
                    let live = sample_times[idx] == t;
                    // On Flow between two frames, the frame before is built
                    // and the frame after is one more moment of it.
                    let fps = comp.drawn_rate().fps();
                    let pair_at = |lt| lumit_core::precomp_flow::pair(layer, nested, lt, fps);
                    let pair = (live && ctx.filed.is_none()).then(|| pair_at(lt)).flatten();
                    if let Some((a, _, _)) = pair {
                        st = a;
                    }
                    let collapsed = matches!(
                        lumit_core::model::collapse_state(doc, comp, layer, lt),
                        lumit_core::model::CollapseState::Active
                    );
                    // The other moments of the nested comp the builder asks
                    // for: the ones this layer is itself rebuilt at, and its
                    // own stack's neighbours. Each goes through the Retime
                    // map the way `st` did.
                    let within = (comp, layer, nested);
                    let others = (&others[..], &opened[idx][..]);
                    let (mut nested_moments, between, measured) = if live {
                        moments::of_nested(ctx, within, &clocks, (t, lt, st), others, collapsed)
                    } else if sampled[idx].hold == Some(Hold::Own) {
                        moments::of_held_nested(ctx, within, &clocks, (t, lt, st), others)
                    } else {
                        moments::of_nested(ctx, within, &clocks, (at, lt, st), others, true)
                    };
                    nested_moments.extend(pair.map(|(_, b, _)| b));
                    let mut inner = PlanContext {
                        held: ctx.held.filter(|_| !guided),
                        ..*ctx
                    };
                    let mut relative = None;
                    if let Some((seen, shared)) = seen.zip(shared) {
                        let context =
                            std::sync::Arc::new(lumit_core::expression::ExpressionContext {
                                document: std::sync::Arc::clone(shared),
                                comp: Some(comp.id),
                                layer: Some(layer.id),
                                comp_time: t,
                                current_depth: 0,
                                inputs: None,
                            });
                        let world = crate::placement::world_placement(comp, layer, t, context);
                        let three_d = layer.switches.three_d;
                        if collapsed {
                            inner.seen_through = Some(seen.within(world, three_d));
                        } else {
                            let (k, gain) = seen.nested(world, three_d, nested);
                            if (k, gain) != (1.0, ctx.magnified) && (!live || input.referenced) {
                                inner.held = None;
                            }
                            (relative, inner.magnified) = (Some(k), gain);
                        }
                    }
                    let chain: Vec<f32> = ctx.chain.iter().copied().chain(relative).collect();
                    let frame_st = || {
                        let lt = clocks.local_time(layer, filed);
                        let at = lumit_core::model::nested_source_time(layer, nested, lt);
                        pair_at(lt).map_or(at, |(a, _, _)| a)
                    };
                    let handed = graph_time::handed((comp, layer, nested), t);
                    let handed = |at| handed(ctx, at);
                    let inner = PlanContext {
                        chain: &chain,
                        between: &between,
                        ahead: &measured,
                        inputs: Some(&handed),
                        filed: (!live || ctx.filed.is_some()).then(frame_st),
                        ..inner
                    };
                    // A rebuild at another moment is made from pixels, so a
                    // held frame only saves the decodes when there is none.
                    if live
                        && !collapsed
                        && nested_moments.is_empty()
                        && inner
                            .held
                            .zip(placed.as_ref().or(shared))
                            .is_some_and(|(held, read)| {
                                // A template's copy is named by its document
                                // alone, as the builder names it.
                                let inputs = layer.graph_inputs.as_ref().filter(|i| {
                                    lumit_core::fx::effects::template::comp_of(i).is_none()
                                });
                                held(read, nested, st, inputs, inner.chain)
                            })
                    {
                        continue;
                    }
                    visited.push(*nested_id);
                    collect_comp_jobs(
                        &inner,
                        nested,
                        st,
                        &nested_moments,
                        jobs,
                        visited,
                        collapsed,
                    );
                    visited.pop();
                }
            }
            LayerKind::Footage { item } => {
                // The one proxy resolution point: which file this
                // item's pixels come from, and the probe to believe about them
                // (always the original's — see `effective_media`).
                let Some((media, probe)) = crate::source::effective_media(doc, probes, *item)
                else {
                    continue;
                };
                // Missing media still draws (docs/07 §3.3): a slate job at
                // comp size, so the layer shows test bars in place of the
                // picture instead of silently vanishing. Sized to the comp
                // because a file we cannot open has no size to report.
                if probe.slates() {
                    let (natural_w, natural_h) = probe.slate_size(comp);
                    jobs.push(CompJob {
                        layer: layer.id,
                        needs_host: true,
                        at: t,
                        item: *item,
                        source: media_source(doc, *item, media),
                        source_frame: 0,
                        target_width: None,
                        natural_w,
                        natural_h,
                        blend: None,
                        flow: None,
                        temporal: Vec::new(),
                        flow_neighbours: Vec::new(),
                        share: 1.0,
                        slate: true,
                        channels: None,
                        shutter: Vec::new(),
                        shutter_flow: None,
                        cuts: Vec::new(),
                    });
                    continue;
                }
                // Not probed yet, or audio-only: no picture. Retried once the
                // probe lands.
                let Some((fps, nat_w, nat_h, src_frames)) = probe.video() else {
                    continue;
                };
                if only_drawn
                    && (faded_out(layer, lt) || outside_frame(comp, layer, lt, nat_w, nat_h))
                {
                    continue;
                }
                // Retime maps local time → source time before the frame pick
                // (the layer's own property is the only map). Its
                // interpolation policy, which sits beside that map rather than
                // inside it, decides nearest vs blend.
                let source_time = layer.source_time_at(lt);
                use lumit_core::retime::Interpolation;
                // Flow only engages where it can help:
                // at 100% or faster every comp frame lands on a source frame,
                // so there is no in-between frame to invent and the policy
                // degrades to Nearest. `always` overrides.
                let speed = layer.speed_at(lt);
                let comp_fps = comp.drawn_rate().fps();
                let flow = match &layer.interpolation {
                    Interpolation::Flow(p) => p
                        .engages(p.read_fps_at(lt, fps), comp_fps, speed)
                        .then(|| p.clone()),
                    _ => None,
                };
                let interp = &layer.interpolation;
                let blend_on = matches!(interp, Interpolation::Blend) || flow.is_some();
                let sample_fps = flow.as_ref().and_then(|p| p.input_fps_at(lt));
                let flow_neighbours =
                    lumit_core::fx::temporal::stack_flow_wants(&layer.effects, layer.switches.fx);
                // A layer that needs flow decodes at its own width whatever the
                // preview tier says: flow measured on a shrunk decode is
                // a different measurement, not the same one smaller. Must match
                // `Stamper::stamp`'s `native` exactly, or the frame's name lies
                // about the width of the pixels in it.
                let native = flow.is_some()
                    || !flow_neighbours.is_empty()
                    || lumit_core::comp_graph::time::layer_measures_motion(doc, layer);
                let target_width = if native {
                    None
                } else {
                    // Decode footage at shown size; the frame's name asks the
                    // same in `Stamper::stamp_layer`.
                    let shown = quality
                        .shown_size
                        .then(|| shown_size.largest_scale(layer))
                        .flatten();
                    quality.target_width_shown(nat_w, shown)
                };
                let target_width = fit_texture(target_width, nat_w, nat_h);
                let (source_frame, blend) = lumit_core::pixels::frame_pick(
                    source_time,
                    fps,
                    src_frames,
                    blend_on,
                    sample_fps,
                );
                // Neighbour source frames for a temporal effect stack
                // (echo/trails, flow motion blur, datamosh): the layer's
                // source at each non-zero offset in the stack's window,
                // mapped through the retime like the primary frame. Empty
                // unless the stack actually reads other frames, so a plain
                // footage layer decodes exactly one frame.
                let comp_dt = comp.frame_seconds();
                let rate = (fps, src_frames);
                let (temporal, share) =
                    ahead::neighbours(layer, (lt, comp_dt), &flow_neighbours, source_frame, rate);
                let share = if flow.is_some() { share } else { 1.0 };
                // Accumulation motion blur above this layer (docs/08 §3.26):
                // the clip at each moment of the open shutter, so the
                // sub-frame re-renders smear footage motion and not only
                // transforms. Each moment is picked the way the Blend policy
                // picks, so a moment on a real frame is that frame alone and
                // one between two is a crossfade of both. Only a layer whose
                // Retime uses Flow gets its moments synthesised by flow, with
                // its own settings: flow can tear on footage it cannot
                // measure, and it runs only where the user switched it on.
                // Empty for every layer no such adjustment covers.
                let mut shutter: Vec<crate::decode::ShutterSample> = opened[idx]
                    .iter()
                    .map(|open| {
                        let sst = layer.source_time_at(open.local);
                        let mixed = !open.held;
                        let (source_frame, blend) =
                            lumit_core::pixels::frame_pick(sst, fps, src_frames, mixed, sample_fps);
                        crate::decode::ShutterSample {
                            offset: open.offset,
                            source_frame,
                            blend,
                        }
                    })
                    .collect();
                // And the clip at each moment it is built again at.
                let measured = others
                    .iter()
                    .filter(|m| flow.is_none() && ctx.ahead.contains(m));
                let measured = measured.map(then_filed);
                ahead::push_moments(&mut shutter, (layer, lt), measured, (fps, src_frames));
                let above = others.iter().map(|m| {
                    let at = clocks.local_time_at(layer, m);
                    let ahead = flow.is_some() && ctx.ahead.contains(m);
                    let mixed = ahead || moments::mixes(ctx.between, m);
                    (moment_filed(m, filed, comp_dt), at, mixed)
                });
                puppet_reference::push_layer_moments(
                    &mut shutter,
                    layer,
                    above,
                    blend.is_none().then_some(source_frame),
                    filed,
                    comp_dt,
                    (fps, sample_fps),
                    src_frames,
                );
                let shutter_flow = match &layer.interpolation {
                    Interpolation::Flow(p) if !shutter.is_empty() => Some(p.clone()),
                    _ => None,
                };
                jobs.push(CompJob {
                    layer: layer.id,
                    needs_host,
                    at: t,
                    item: *item,
                    source: media_source(doc, *item, media),
                    source_frame,
                    target_width,
                    natural_w: nat_w,
                    natural_h: nat_h,
                    blend,
                    flow,
                    temporal,
                    // Flow motion blur / Datamosh measure motion between
                    // this frame and their requested neighbour (already
                    // in `temporal`) — one entry each when both are live,
                    // since they want opposite directions.
                    flow_neighbours,
                    share,
                    slate: false,
                    channels: lumit_core::fx::temporal::stack_extracted_channels(
                        &layer.effects,
                        layer.switches.fx,
                    ),
                    shutter,
                    shutter_flow,
                    cuts: Vec::new(),
                });
            }
        }
    }
}
