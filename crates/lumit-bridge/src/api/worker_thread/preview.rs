use super::*;
use lumit_core::model::EffectInstance;

mod artwork;

#[frb(ignore)]
pub struct RenderCompRequestWithPreview {
    pub comp: CompositionReference,
    pub frame: u64,
    pub scale: f32,

    pub layer: Option<LayerReference>,
    pub occurrence: Option<(Uuid, Uuid)>,

    pub graph_instances: Option<(Uuid, Vec<EffectInstance>)>,
    pub effects: Option<Vec<EffectInstance>>,

    pub drivers: Option<Vec<EffectInstance>>,
    pub transform: Option<crate::api::layer::BridgeTransform>,

    pub text: Option<crate::api::assets::BridgeTextDocument>,

    pub paint: Option<Vec<crate::api::layer::BridgeStroke>>,

    pub clip_retime: Option<(Uuid, crate::api::effect::BridgeScalar)>,
    pub solid: Option<(crate::api::assets::BridgeColourRgba, bool)>,

    pub retime: Option<crate::api::effect::BridgeScalar>,

    pub contents: Option<Vec<crate::api::shape::BridgeShapeEntry>>,

    pub masks: Option<Vec<crate::api::layer::BridgeMask>>,
}

#[frb(ignore)]
fn apply_text_preview(
    kind: &mut lumit_core::model::LayerKind,
    document: crate::api::assets::BridgeTextDocument,
    offset: lumit_core::time::Rational,
) -> (f64, f64) {
    if let lumit_core::model::LayerKind::Text { document: existing } = kind {
        if let Ok(mut written) = crate::api::assets::document::text_document_of(document, offset) {
            let shift = lumit_text::restyle::shift(existing, &written);

            written.captions = existing.captions.clone();
            *existing = written;
            return shift;
        }
    }
    (0.0, 0.0)
}

fn staged_clip<'a>(
    layer: &'a mut lumit_core::model::Layer,
    staged: &[lumit_core::model::EffectInstance],
) -> Option<&'a mut lumit_core::sequence::Clip> {
    let first = staged.first()?;
    let lumit_core::model::LayerKind::Sequence { clips } = &mut layer.kind else {
        return None;
    };
    clips.iter_mut().find(|c| {
        c.effects.iter().any(|e| e.id == first.id)
            || (c.id == first.id && crate::api::layer::clip_transform::is_intrinsic(first))
    })
}

pub(super) fn render_edit_preview(
    req: crate::api::cut::EditPreview,
    state: &mut WorkerState,
    stream: &mut WorkerResponseStream,
) -> Result<(), BridgeError> {
    if !crate::realtime::live_update() {
        return Ok(());
    }
    let (base, revision) = {
        let project = state.project.state()?;
        let project = project.read().map_err(|_| BridgeError::ReadFailed)?;
        project.store.snapshot_and_revision()
    };
    let (comp, frame, scale) = (req.comp.clone(), req.frame, req.scale);
    let Some(document) = req.stage(base, revision)? else {
        return Ok(());
    };
    publish_preview(state, stream, &comp, frame, scale, document.into())
}

#[frb(ignore)]
pub(super) fn render_comp_with_preview(
    mut req: RenderCompRequestWithPreview,
    state: &mut WorkerState,
    stream: &mut WorkerResponseStream,
) -> Result<(), BridgeError> {
    let mut document = {
        let document = state.project.state()?;
        let document = document.read().map_err(|_| BridgeError::ReadFailed)?;
        (*document.store.snapshot()).clone()
    };

    let (source_frame, isolated) = artwork::Preview::begin(&document, &req)?;
    if let Some(layer) = req.layer.as_ref().filter(|_| req.text.is_some()) {
        crate::captioning::titles_edit::preview(&mut document, layer, source_frame, &mut req.text)?;
    }
    let staged_graph_inputs = match (&req.layer, &req.effects) {
        (Some(layer_ref), Some(staged)) => staged.first().is_some_and(|first| {
            document
                .comp(layer_ref.comp_id)
                .and_then(|c| c.layers.iter().find(|l| l.id == layer_ref.layer_id))
                .is_some_and(|layer| crate::api::layer::is_graph_inputs(&document, layer, first))
        }),
        _ => false,
    };

    let staged_effects = req
        .effects
        .filter(|staged| !lumit_core::grade::groups::stage(&mut document, staged));

    if let (Some(layer), Some((colour, all))) = (&req.layer, req.solid) {
        crate::api::layer_solid::stage_solid(&mut document, layer, colour, all);
    }

    if let Some((id, staged)) = req.graph_instances {
        let graph = document
            .comp_mut(id)
            .and_then(|c| c.graph.as_mut())
            .ok_or(BridgeError::InvalidComp)?;
        for node in &mut graph.nodes {
            let lumit_core::comp_graph::GraphNode::Fx(instance) = node else {
                continue;
            };
            if let Some(replacement) = staged.iter().find(|i| i.id == instance.id) {
                *instance = replacement.clone();
            }
        }
    }

    let Some(layer_ref) = req.layer else {
        return publish_preview(
            state,
            stream,
            &req.comp,
            req.frame,
            req.scale,
            document.into(),
        );
    };
    let comp = document
        .comp_mut(layer_ref.comp_id)
        .ok_or(BridgeError::InvalidComp)?;

    let index = comp
        .layers
        .iter()
        .position(|i| i.id == layer_ref.layer_id)
        .ok_or(BridgeError::InvalidLayer)?;

    if let Some(effects) = staged_effects {
        let layer = &mut comp.layers[index];
        if let Some(first) = effects
            .first()
            .filter(|f| lumit_core::fx::effects::template::comp_of(f).is_some())
        {
            let first = first.clone();
            match crate::api::template::copy::clip_of_inputs(layer, &first) {
                Some(id) => {
                    if let lumit_core::model::LayerKind::Sequence { clips } = &mut layer.kind {
                        if let Some(clip) = clips.iter_mut().find(|c| c.id == id) {
                            let before = clip.inputs.take();
                            clip.inputs =
                                crate::api::template::copy::stored(first, before.as_ref());
                        }
                    }
                }
                None => {
                    let before = layer.graph_inputs.take();
                    layer.graph_inputs = crate::api::template::copy::stored(first, before.as_ref());
                }
            }
        } else if staged_graph_inputs {
            layer.graph_inputs = effects.into_iter().next();
        } else if effects
            .first()
            .is_some_and(|f| layer.styles.iter().any(|s| s.id == f.id))
        {
            layer.styles = effects;
        } else if lumit_render::model_material::owns(layer, &effects) {
            crate::api::place::stage_rows(comp, index, effects);
        } else if lumit_render::model_motion::owns(layer, &effects) {
            lumit_render::model_motion::stage(&*layer_ref.snapshot()?, layer, &effects);
        } else if let Some(clip) = staged_clip(layer, &effects) {
            clip.set_control_stack(effects);
        } else {
            layer.effects = effects;
        }
    }
    if let Some(drivers) = req.drivers {
        comp.layers[index].graph.nodes = drivers;
    }
    if let Some(document) = req.text {
        let layer = &mut comp.layers[index];
        let offset = layer.start_offset.0;

        let shift = apply_text_preview(&mut layer.kind, document, offset);
        let moves = lumit_text::restyle::moves(comp, comp.layers[index].id, shift);
        lumit_text::restyle::apply(comp, moves);
    }
    if let Some(paint) = req.paint {
        let offset = comp.layers[index].start_offset.0;
        comp.layers[index].paint = paint
            .into_iter()
            .map(|s| s.write_at(offset))
            .collect::<Result<Vec<_>, _>>()?;
    }
    if let Some(map) = req.retime {
        let offset = comp.layers[index].start_offset.0;
        if let (Ok(animation), Some(retime)) =
            (map.animation_at(offset), comp.layers[index].retime.clone())
        {
            comp.layers[index].retime = Some(lumit_core::anim::Property {
                animation,
                extra: retime.extra,
            });
        }
    }
    if let Some((clip, map)) = req.clip_retime {
        crate::editorial_placement::preview_retime(&mut comp.layers[index], clip, map)?;
    }
    if let Some(masks) = req.masks {
        let offset = comp.layers[index].start_offset.0;
        let written: Result<Vec<_>, _> = masks.into_iter().map(|m| m.write(offset)).collect();
        if let Ok(written) = written {
            comp.layers[index].masks = written;
        }
    }
    if let Some(items) = req.contents {
        let offset = comp.layers[index].start_offset.0;

        let at = comp
            .frame_rate
            .time_of_frame(source_frame)
            .ok()
            .map(|t| t.0);
        let layer = &mut comp.layers[index];
        if let lumit_core::model::LayerKind::Shape { contents } = &mut layer.kind {
            if let Ok(written) = crate::api::shape::write_entries(&items, contents, offset, at) {
                let shift = lumit_core::shape::corner_shift(contents, &written);
                *contents = written;
                if let Some(masks) = lumit_core::shape::masks_on_art(&layer.masks, shift) {
                    layer.masks = masks;
                }
                for (property, delta) in [
                    (&mut layer.transform.position_x, shift.0),
                    (&mut layer.transform.position_y, shift.1),
                ] {
                    if let lumit_core::anim::Animation::Static(value) = &mut property.animation {
                        *value += delta;
                    }
                }
            }
        }
    }
    if let Some(transform) = &req.transform {
        transform.write_layer(&mut comp.layers[index])?;
        crate::api::layer_solid::stage_own_colour(&mut document, &layer_ref, transform);
    }

    if let Some(preview) = isolated {
        preview.finish(&mut document)?;
    }
    publish_preview(
        state,
        stream,
        &req.comp,
        req.frame,
        req.scale,
        document.into(),
    )
}

#[frb(ignore)]
pub(super) fn publish_preview(
    state: &mut WorkerState,
    stream: &mut WorkerResponseStream,
    comp: &CompositionReference,
    frame: u64,
    asked: f32,
    mut document: std::sync::Arc<lumit_core::model::Document>,
) -> Result<(), BridgeError> {
    if !crate::realtime::live_update() || state.playback.is_some() {
        return Ok(());
    }
    let wireframe = crate::realtime::wireframe_drags();
    if wireframe {
        crate::realtime::wireframe_document(std::sync::Arc::make_mut(&mut document));
    }
    let full_res = crate::realtime::full_res_drags();
    let settled =
        (!wireframe && !full_res && sharpen::has_flare(&document)).then(|| document.clone());
    if settled.is_some() {
        crate::realtime::draft_flares(std::sync::Arc::make_mut(&mut document));
    }

    state.serve_active();
    let document = viewed_through(state.prefix.clone(), state.camera_view(), document);
    let settled = settled.map(|d| viewed_through(state.prefix.clone(), state.camera_view(), d));
    let _memo = lumit_eval::key_memo::KeyMemo::enter();
    let view = state.view_id();
    let limit = crate::realtime::drag_limit();
    let started = web_time::Instant::now();
    let divisor = if wireframe || full_res {
        1
    } else {
        let pixels = crate::preview_size::pixels(&document, comp.id, asked);
        crate::preview_size::drag_divisor(comp.id, view, asked, pixels, limit, started)
    };
    let divisor = if divisor > 1
        && settled.is_none()
        && state
            .renderer
            .recomposites(&document, comp.id, frame, still_quality(asked))
    {
        1
    } else {
        divisor
    };
    let scale = asked / divisor as f32;
    lumit_render::build::set_outlines_only(wireframe);
    let yields = state.renderer.frames_yielded();
    watched(state, stream, frame, false, |state, stream| {
        let _draft = (divisor > 1)
            .then(|| lumit_render::plan::drag_preview(still_quality(scale).display_scale));
        publish_frame(
            state,
            comp.id,
            frame,
            scale,
            &document,
            stream,
            BridgePlaybackMode::EveryFrame,
            false,
        );
    });
    lumit_render::build::set_outlines_only(false);
    // Asking for the frame again would show the committed one over the drag.
    state.black = None;

    if state.renderer.frames_yielded() != yields {
        crate::preview_size::yielded(comp.id, view, asked, divisor);
    } else if !wireframe {
        let cost = started.elapsed().as_secs_f64();
        crate::preview_size::observe_drag(comp.id, view, asked, divisor, cost, limit);
    }
    state.sharpen = None;
    if !wireframe && (divisor > 1 || settled.is_some()) {
        let full = settled.unwrap_or_else(|| document.clone());
        sharpen::after_coarse(state, comp, frame, asked, divisor, document, full, true);
    }
    Ok(())
}
