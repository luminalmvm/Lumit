use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn collect_graph_jobs(
    ctx: &PlanContext<'_>,
    comp: &Composition,
    graph: &lumit_core::comp_graph::CompGraph,
    t: f64,
    moments: &[f64],
    jobs: &mut Vec<CompJob>,
    visited: &mut Vec<Uuid>,
    pictures_fed: bool,
) {
    let PlanContext {
        doc,
        shared,
        quality,
        probes,
        held,
        ..
    } = *ctx;
    let picks: Vec<(Uuid, i64)> = graph
        .nodes
        .iter()
        .filter_map(|node| match node {
            lumit_core::comp_graph::GraphNode::Fx(inst)
                if inst.effect.match_name == lumit_core::comp_graph::SWITCH =>
            {
                let at = graph.plain_switch_index(inst, t)?;
                moments
                    .iter()
                    .all(|m| graph.plain_switch_index(inst, *m) == Some(at))
                    .then_some((inst.id, at))
            }
            _ => None,
        })
        .collect();
    let live = graph
        .output_id()
        .map(|output| graph.cone_picked(output, &picks))
        .unwrap_or_default();
    for node in graph.nodes.iter().filter(|n| live.contains(&n.id())) {
        if let lumit_core::comp_graph::GraphNode::Fx(inst) = node {
            nested_graph_jobs(ctx, inst, t, moments, jobs, visited);
            continue;
        }
        let (id, item) = match node {
            lumit_core::comp_graph::GraphNode::Read { id, item, .. } => (id, item),
            lumit_core::comp_graph::GraphNode::Input { id, input } => {
                match input.preview.as_ref().filter(|_| !pictures_fed) {
                    Some(item) => (id, item),
                    None => continue,
                }
            }
            _ => continue,
        };
        let Some(project_item) = doc.item(*item) else {
            continue;
        };
        let Some(layer) = lumit_core::comp_graph::read_layer(*id, project_item, comp) else {
            continue;
        };
        match &layer.kind {
            LayerKind::Precomp { comp: nested_id } => {
                if visited.contains(nested_id) {
                    continue;
                }
                let Some(nested) = doc.comp(*nested_id) else {
                    continue;
                };
                if !ctx.media.needs_decode(doc, nested) {
                    continue;
                }
                let start = jobs.len();
                visited.push(*nested_id);
                collect_comp_jobs(ctx, nested, t, moments, jobs, visited, false);
                visited.pop();
                if jobs[start..].iter().any(|job| !job.slate)
                    && moments.is_empty()
                    && held
                        .zip(shared)
                        .is_some_and(|(held, read)| held(read, nested, t, None, ctx.chain))
                {
                    jobs.truncate(start);
                }
            }
            LayerKind::Footage { item } => {
                let Some((media, probe)) = crate::source::effective_media(doc, probes, *item)
                else {
                    continue;
                };
                if probe.slates() {
                    jobs.push(CompJob {
                        channels: None,
                        layer: *id,
                        needs_host: true,
                        at: t,
                        item: *item,
                        source: media_source(doc, *item, media),
                        source_frame: 0,
                        target_width: None,
                        natural_w: comp.width,
                        natural_h: comp.height,
                        blend: None,
                        flow: None,
                        temporal: Vec::new(),
                        flow_neighbours: Vec::new(),
                        slate: true,
                        shutter: Vec::new(),
                        shutter_flow: None,
                        cuts: Vec::new(),
                    });
                    continue;
                }
                let Some((fps, nat_w, nat_h, src_frames)) = probe.video() else {
                    continue;
                };
                let (source_frame, blend) =
                    lumit_core::pixels::frame_pick(t, fps, src_frames, false, None);
                let mut shutter = Vec::new();
                let comp_dt = 1.0 / comp.frame_rate.fps().max(1.0);
                let read = moments.iter().map(|&tau| {
                    (
                        moments::moment_offset(tau, t, comp_dt),
                        tau,
                        moments::has(ctx.between, tau),
                    )
                });
                moments::push_moments(&mut shutter, read, (fps, None), src_frames);
                jobs.push(CompJob {
                    channels: None,
                    layer: *id,
                    needs_host: false,
                    at: t,
                    item: *item,
                    source: media_source(doc, *item, media),
                    source_frame,
                    target_width: quality.target_width(nat_w),
                    natural_w: nat_w,
                    natural_h: nat_h,
                    blend,
                    flow: None,
                    temporal: Vec::new(),
                    flow_neighbours: Vec::new(),
                    slate: false,
                    shutter,
                    shutter_flow: None,
                    cuts: Vec::new(),
                });
            }
            _ => {}
        }
    }
}

pub(super) fn nested_graph_jobs(
    ctx: &PlanContext<'_>,
    inst: &lumit_core::model::EffectInstance,
    t: f64,
    moments: &[f64],
    jobs: &mut Vec<CompJob>,
    visited: &mut Vec<Uuid>,
) {
    if !inst.enabled || inst.effect.match_name != lumit_core::comp_graph::NODE_GRAPH {
        return;
    }
    let Some(named) = lumit_core::fx::effects::node_graph::comp_of(inst) else {
        return;
    };
    if visited.contains(&named) {
        return;
    }
    let Some(nested) = ctx.doc.comp(named) else {
        return;
    };
    let ctx = &PlanContext {
        between: &[],
        ..*ctx
    };
    visited.push(named);
    match nested.graph.as_ref() {
        Some(graph) => collect_graph_jobs(ctx, nested, graph, t, moments, jobs, visited, true),
        None => collect_comp_jobs(ctx, nested, t, moments, jobs, visited, false),
    }
    visited.pop();
}
