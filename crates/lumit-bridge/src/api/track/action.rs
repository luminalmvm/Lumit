use super::*;
use lumit_core::{
    fx::effects::camera_track,
    model::{EffectInstance, EffectNamespace, Layer},
    planes::sources,
};

pub(super) fn press(
    layer: LayerReference,
    effect: Uuid,
    param: String,
    frame: Option<u64>,
) -> Result<(), BridgeError> {
    if let Some(pressed) = crate::api::denoise::try_press(&layer, effect, &param, frame) {
        return pressed;
    }
    if let Some(pressed) = crate::api::roto::clip::try_press(&layer, effect, &param) {
        return pressed;
    }
    let item = layer.item()?;
    let fx = sources::instance(&item, effect).ok_or(BridgeError::InvalidEffect)?;
    let shown = sources::behind(&item, effect);
    let shown = shown.as_deref();

    if lumit_core::planes::task_of(fx).is_some() {
        let source = crate::api::roto::source_of(layer.project_id, shown);
        if param != crate::api::planes::ANALYSE {
            return crate::api::planes::press(source, fx, &param, None);
        }
        let source = source?;
        let comp = layer.composition()?;
        use lumit_core::planes::AnalysisSpan;
        let range = match lumit_core::planes::analysis_span(fx, Some(&item), &comp) {
            AnalysisSpan::All => None,
            AnalysisSpan::Empty => {
                lumit_render::planes::note_refusal(
                    fx.id,
                    lumit_render::planes::PlaneFailure::NoFrames,
                );
                return Err(BridgeError::InvalidTime);
            }
            AnalysisSpan::Bounded(a, b) => Some((
                crate::api::roto::source_frame_at(source, a)?,
                crate::api::roto::source_frame_at(source, b)?,
            )),
        };
        return crate::api::planes::press(Ok(source), fx, &param, range);
    }

    let span = layer
        .composition()
        .ok()
        .and_then(|comp| lumit_core::planes::source_span(fx, Some(&item), &comp));
    if fx.effect.match_name == lumit_core::fx::effects::stabilise::MATCH_NAME {
        return crate::api::stabilise::press(&layer, &item, fx, &param, frame);
    }

    if fx.effect.match_name == lumit_core::roto::ROTO_BRUSH {
        let source = crate::api::roto::source_of(layer.project_id, shown);
        let range = crate::api::roto::analysis_range(&source, span);
        return crate::api::roto::press(source, fx, &param, range);
    }

    if fx.effect.match_name == "extract_channels" {
        return match param.as_str() {
            "reload" => layer.reload_extract_channels(effect),
            _ => Err(BridgeError::InvalidParam),
        };
    }

    if fx.effect.match_name == lumit_core::track::PLANAR_TRACK {
        return match param.as_str() {
            CANCEL => {
                lumit_render::track::cancel(effect);
                Ok(())
            }
            PIN => create_corner_pin(layer, effect),
            TRANSFORM_KEYS => create_transform_keys(layer, effect),
            ANALYSE => {
                let item = shown.ok_or(BridgeError::NotFootage)?;
                let job = match item.kind {
                    LayerKind::Footage { item: media } => {
                        let (path, fingerprint) = media_source(&layer, media)?;
                        lumit_render::track::planar_job_for(item, path, &fingerprint, true)
                    }
                    _ => {
                        lumit_render::track::planar_job_for_precomp(&snapshot(&layer)?, item, true)
                    }
                }
                .ok_or(BridgeError::NotFootage)?;
                match lumit_render::track::request(job.within(span)) {
                    lumit_render::track::Requested::Started => Ok(()),
                    _ => Err(BridgeError::AnalysisBusy),
                }
            }
            _ => Err(BridgeError::InvalidParam),
        };
    }

    if fx.effect.match_name == lumit_core::fx::effects::track_points::MATCH_NAME {
        return match param.as_str() {
            CANCEL => {
                lumit_render::track::cancel(effect);
                Ok(())
            }
            ANALYSE => {
                let item = shown.ok_or(BridgeError::NotFootage)?;
                let job = match item.kind {
                    LayerKind::Footage { item: media } => {
                        let (path, fingerprint) = media_source(&layer, media)?;
                        lumit_render::track::points_job_for(item, fx, path, &fingerprint, true)
                    }
                    _ => lumit_render::track::points_job_for_precomp(
                        &snapshot(&layer)?,
                        item,
                        fx,
                        true,
                    ),
                }
                .ok_or(BridgeError::NotFootage)?;
                match lumit_render::track::request(job.within(span)) {
                    lumit_render::track::Requested::Started => Ok(()),
                    _ => Err(BridgeError::AnalysisBusy),
                }
            }
            _ => Err(BridgeError::InvalidParam),
        };
    }

    if lumit_core::fx::effects::smoke::bakes_a_walk(&fx.effect.match_name) {
        return match param.as_str() {
            CANCEL => {
                lumit_render::track::cancel(effect);
                Ok(())
            }
            "bake" => {
                let project = layer.project()?;
                let doc = project
                    .read()
                    .map_err(|_| BridgeError::ReadFailed)?
                    .store
                    .snapshot();
                let asked = crate::project_cache::press(
                    &project,
                    doc,
                    layer.comp_id,
                    layer.layer_id,
                    effect,
                );
                match asked {
                    lumit_render::track::Requested::Started => Ok(()),
                    _ => Err(BridgeError::AnalysisBusy),
                }
            }
            _ => Err(BridgeError::InvalidParam),
        };
    }

    if matches!(fx.effect.namespace, EffectNamespace::Ofx) {
        return press_plugin(layer, effect, param, frame.unwrap_or(0));
    }
    if fx.effect.match_name != lumit_core::track::CAMERA_TRACK {
        return Err(BridgeError::InvalidParam);
    }

    let worn = &item;
    let shown = shown.ok_or(BridgeError::NotFootage)?;
    let media = lumit_core::track::tracked_source_id(shown).ok_or(BridgeError::NotFootage)?;
    let gone = camera_track::removed(fx);
    match param.as_str() {
        CANCEL => {
            lumit_render::track::cancel(camera_track::repaired(media, &gone));
            Ok(())
        }
        ANALYSE => {
            let job = camera_job(&layer, worn, fx, gone)?;
            match lumit_render::track::request(job) {
                lumit_render::track::Requested::Started => Ok(()),
                _ => Err(BridgeError::AnalysisBusy),
            }
        }
        _ => Err(BridgeError::InvalidParam),
    }
}

pub(super) fn camera_job(
    layer: &LayerReference,
    worn: &Layer,
    fx: &EffectInstance,
    gone: Vec<camera_track::Removed>,
) -> Result<lumit_render::track::Job, BridgeError> {
    let item = sources::behind(worn, fx.id).ok_or(BridgeError::NotFootage)?;
    let item = item.as_ref();
    let media = lumit_core::track::tracked_source_id(item).ok_or(BridgeError::NotFootage)?;
    let job = match item.kind {
        LayerKind::Footage { .. } => {
            let (path, fingerprint) = media_source(layer, media)?;
            lumit_render::track::job_for(item, path, &fingerprint, true)
        }
        _ => lumit_render::track::job_for_precomp(&snapshot(layer)?, item, true),
    }
    .ok_or(BridgeError::NotFootage)?;
    let comp = layer.composition()?;
    let span = lumit_core::planes::source_span(fx, Some(worn), &comp);
    Ok(job.within(span).repaired(gone))
}
