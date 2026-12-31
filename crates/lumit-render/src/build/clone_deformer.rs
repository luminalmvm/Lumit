use std::sync::Arc;

use lumit_core::expression::ExpressionContext;
use lumit_core::group::retime::GroupClocks;

use super::points_input_for;

#[allow(clippy::too_many_arguments)]
pub(super) fn carriage(
    doc: &Arc<lumit_core::model::Document>,
    comp: &lumit_core::model::Composition,
    layer: &lumit_core::model::Layer,
    at: usize,
    lt: f64,
    t_comp: f64,
    projection: lumit_core::fx::points::Projection,
    audio: &dyn lumit_core::fx::registry::AudioTap,
    clone: (u32, u32),
) -> (
    Option<Arc<lumit_core::fx::effects::clone_deformer::CloneShapes>>,
    Option<Arc<lumit_core::fx::effects::clone_deformer::BooleanShape>>,
) {
    use lumit_core::fx::effects::clone_deformer as d;
    use lumit_core::fx::effects::clone_to_points::{CloneToPoints, DIST_LAYOUT};
    use lumit_core::fx::registry::EffectMetadata;
    use lumit_core::model::{EffectValue, LayerKind};
    let effects = &layer.effects;
    let Some(e) = effects.get(at) else {
        return (None, None);
    };
    let clocks = GroupClocks::new(comp);
    let context_of = |l: &lumit_core::model::Layer| {
        Arc::new(ExpressionContext {
            document: doc.clone(),
            comp: Some(comp.id),
            layer: Some(l.id),
            comp_time: clocks.comp_time(l.id, t_comp),
            current_depth: 0,
            inputs: None,
        })
    };
    let context = context_of(layer);
    let outline = |l: &lumit_core::model::Layer, t: f64| -> Option<(d::Outline, [f32; 2])> {
        let llt = clocks.local_time(l, t);
        let (line, size) = match &l.kind {
            LayerKind::Shape { contents } => {
                let contents = lumit_core::shape::contents_at(contents, llt, &context_of(l));
                let (x0, y0, x1, y1) = lumit_core::shape::contents_bounds(&contents, llt)?;
                (
                    lumit_core::shape::outline_at(&contents, llt),
                    [(x1 - x0).max(1.0) as f32, (y1 - y0).max(1.0) as f32],
                )
            }
            _ => {
                let (w, h) = lumit_text::seed::seed_size(doc, comp, l);
                (
                    lumit_core::mask::mask_path_at(&l.masks, None, true, llt),
                    [w as f32, h as f32],
                )
            }
        };
        let contours = d::contours_of(&line);
        (!contours.is_empty()).then_some((contours, size))
    };
    let boolean_of = |e: &lumit_core::model::EffectInstance| {
        e.layer_ref(d::BOOLEAN_LAYER)
            .and_then(|id| comp.layers.iter().find(|l| l.id == id))
            .and_then(|target| {
                let (own, size) = outline(target, t_comp)?;
                let placed =
                    lumit_core::fx::points::layer_path(comp, layer, target, t_comp, &context);
                Some(Arc::new(d::BooleanShape {
                    own,
                    size,
                    placed: d::contours_of(&placed),
                }))
            })
    };
    let boolean = boolean_of(e);
    let is_vector = |x: &lumit_core::model::EffectInstance| {
        x.effect.match_name == d::MATCH_NAME
            && matches!(x.param("mode"), Some(EffectValue::Choice(d::MODE_VECTOR)))
    };
    let vector = is_vector(e);
    let mut chain = Vec::new();
    let mut above = None;
    for x in effects[..at].iter().rev().filter(|x| x.enabled) {
        if is_vector(x) {
            chain.push(x);
            continue;
        }
        above = Some(x);
        break;
    }
    chain.reverse();
    let markers = lumit_core::fx::markers::MarkerContext::for_comp(comp);
    let diag = (comp.width as f32).hypot(comp.height as f32);
    let drivers = lumit_core::fx::drivers::resolve_drivers_cloned(
        &layer.graph,
        lt,
        context.clone(),
        Some(audio),
        projection,
        clone,
    );
    let rows_of = |x: &lumit_core::model::EffectInstance| {
        lumit_core::fx::resolved::resolve_instance(
            x,
            &drivers,
            lt,
            diag,
            1.0,
            &markers,
            context.clone(),
        )
    };
    let copies = above
        .filter(|_| vector)
        .filter(|x| x.effect.match_name == "clone_to_points")
        .and_then(|x| {
            let def = lumit_core::fx::catalogue::BUILTIN_DEFS.get(&x.effect.match_name)?;
            let mut stream = points_input_for(
                layer,
                x,
                def,
                lt,
                0.0,
                projection,
                &context,
                audio,
                clone,
                &Default::default(),
            )
            .streams
            .into_iter()
            .next()
            .filter(|s| !s.is_empty())?;
            stream.projection = projection;
            let (at, points) = ((t_comp, t_comp), Some(stream.len()));
            let _on = lumit_core::expression::OnLayer::at(context.clone(), lt);
            let planned = CloneToPoints::planned(x, doc, comp, &clocks, at, lt, points);
            let (fw, fh) = lumit_text::seed::seed_size(doc, comp, layer);
            let pictures: Vec<(d::Outline, [f32; 2])> = planned
                .iter()
                .map(|p| {
                    let p = p.as_ref().filter(|p| p.layer != layer.id)?;
                    let l = comp.layers.iter().find(|l| l.id == p.layer)?;
                    if !matches!(l.kind, LayerKind::Shape { .. }) {
                        return None;
                    }
                    if lumit_core::fx::builtins::stamps_unplaced(x, "clone_layer") {
                        return outline(l, p.at.time);
                    }
                    let comp = clocks.on_clock(comp, p.at.on);
                    let line =
                        lumit_core::fx::points::layer_path(&comp, layer, l, p.at.time, &context);
                    let contours = d::contours_of(&line);
                    (!contours.is_empty()).then_some((contours, [fw as f32, fh as f32]))
                })
                .collect::<Option<_>>()?;
            let rows = rows_of(x);
            let p = rows.iter().next()?.params;
            let inst = CloneToPoints {
                time_step: p.float(
                    CloneToPoints::DERIVED_TIME_STEP,
                    CloneToPoints::read(p).time_step,
                ),
                ..CloneToPoints::read(p)
            };
            let of = CloneToPoints::handed(p, pictures.len());
            let mut stamps = inst.stamps(&stream, of);
            if inst.distribution == DIST_LAYOUT {
                let units: Vec<[f32; 2]> = (0..stamps.len())
                    .map(|i| {
                        let size = pictures
                            .get(stamps.index_of(i) as usize)
                            .map_or([1.0; 2], |(_, size)| *size);
                        inst.fit(size, 1.0).unit
                    })
                    .collect();
                inst.laid_out(&mut stamps, |i| units.get(i).copied().unwrap_or([1.0; 2]));
            }
            Some(d::shape_copies(inst, &stamps, &pictures))
        });
    let Some(copies) = copies else {
        return (None, boolean);
    };
    let (fw, fh) = lumit_text::seed::seed_size(doc, comp, layer);
    let frame = [fw as f32, fh as f32];
    let deformer = |x: &lumit_core::model::EffectInstance| {
        let rows = rows_of(x);
        let read = rows.iter().next().map(|r| d::CloneDeformer::read(r.params));
        read
    };
    let mut outline: Option<d::Outline> = copies
        .iter()
        .all(|c| c.opacity >= 0.999)
        .then(|| copies.iter().flat_map(|c| c.contours.clone()).collect());
    for x in &chain {
        outline = outline.and_then(|o| deformer(x)?.on_paths(&o, boolean_of(x).as_deref(), frame));
    }
    let copies = match (chain.is_empty(), &outline) {
        (true, _) => copies,
        (false, Some(o)) => vec![d::ShapeCopy {
            contours: o.clone(),
            opacity: 1.0,
        }],
        (false, None) => return (None, boolean),
    };
    let result = outline.and_then(|o| deformer(e)?.on_paths(&o, boolean.as_deref(), frame));
    (Some(Arc::new(d::CloneShapes { copies, result })), boolean)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
