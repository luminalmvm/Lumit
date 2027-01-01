use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use lumit_core::fx::effects::camera_track;
use lumit_render::{planes, roto, stabilise, track};
use lumit_script::{Action, ScriptError};
use uuid::Uuid;

use crate::api::{layer::LayerReference, track::fire_effect_action};

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn headless(
    state: crate::api::state::LumitBridgeState,
    action: Action,
    stop: &AtomicBool,
) -> Result<(), ScriptError> {
    registered(state, |project| press(project, action, stop))
        .unwrap_or_else(|| Err(ScriptError::Failed("The project cannot be opened.".into())))
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn registered<T>(
    state: crate::api::state::LumitBridgeState,
    read: impl FnOnce(Uuid) -> T,
) -> Option<T> {
    use crate::api::state::PROJECTS;
    use std::sync::{Arc, RwLock};

    struct Registered(Uuid);
    impl Drop for Registered {
        fn drop(&mut self) {
            if let Ok(mut projects) = PROJECTS.write() {
                projects.remove(&self.0);
            }
        }
    }

    let id = Uuid::now_v7();
    let projects = PROJECTS.write();
    projects.ok()?.insert(id, Arc::new(RwLock::new(state)));
    let _registered = Registered(id);
    Some(read(id))
}

pub(crate) fn press(project: Uuid, a: Action, stop: &AtomicBool) -> Result<(), ScriptError> {
    let layer = LayerReference::new(project, a.comp, a.layer);
    let item = layer
        .item()
        .map_err(|_| ScriptError::NotFound("The layer has gone.".into()))?;
    let fx = lumit_core::planes::sources::instance(&item, a.effect)
        .ok_or_else(|| ScriptError::NotFound("The effect has gone.".into()))?;
    let name = fx.effect.match_name.as_str();
    if !matches!(
        a.param.as_str(),
        "analyse"
            | "bake"
            | "propagate"
            | "learn"
            | "cancel"
            | "use_frame"
            | "pin"
            | "transform_keys"
            | "reload"
    ) || fx.effect.namespace == lumit_core::model::EffectNamespace::Ofx
    {
        return Err(ScriptError::BadArgs(
            "This action needs the effect panel.".into(),
        ));
    }
    let id = if name == lumit_core::track::CAMERA_TRACK {
        let source = lumit_core::planes::sources::played(&item, a.effect);
        let source = lumit_core::track::tracked_source_id(&source)
            .ok_or_else(|| ScriptError::BadArgs("The camera needs a source.".into()))?;
        camera_track::repaired(source, &camera_track::removed(fx))
    } else {
        a.effect
    };
    fire_effect_action(layer.clone(), a.effect, a.param.clone(), Some(a.frame))
        .map_err(|e| ScriptError::Failed(format!("{} could not run {}: {e:?}.", name, a.param)))?;
    if !matches!(a.param.as_str(), "analyse" | "bake" | "propagate" | "learn") {
        return Ok(());
    }
    let mut last = None;
    loop {
        if stop.load(Ordering::Relaxed) && a.param != "learn" {
            let _ = fire_effect_action(layer, a.effect, "cancel".into(), None);
            return Err(ScriptError::Stopped);
        }
        let step = if a.param == "learn" {
            let status = crate::api::denoise::noise_status(layer.clone(), a.effect);
            if !status.busy {
                return if status.failure == 0 {
                    Ok(())
                } else {
                    Err(ScriptError::Failed("There was no noise to measure.".into()))
                };
            }
            Some((0, 0))
        } else if name == lumit_core::roto::ROTO_BRUSH {
            match roto::progress(id) {
                Some(roto::Progress::Queued) => Some((0, 0)),
                Some(roto::Progress::Solving { done, total, .. }) => Some((done, total)),
                Some(roto::Progress::Done) => return Ok(()),
                Some(roto::Progress::Cancelled) => return Err(ScriptError::Stopped),
                Some(roto::Progress::Failed(e)) => {
                    return Err(ScriptError::Failed(format!("Roto brush: {e:?}.")))
                }
                None => None,
            }
        } else if lumit_core::planes::task_of(fx).is_some() {
            match planes::progress(id) {
                Some(planes::Progress::Queued) => Some((0, 0)),
                Some(planes::Progress::Solving { done, total }) => Some((done, total)),
                Some(planes::Progress::Done) => return Ok(()),
                Some(planes::Progress::Cancelled) => return Err(ScriptError::Stopped),
                Some(planes::Progress::Failed(e)) => {
                    return Err(ScriptError::Failed(format!("{name}: {e:?}.")))
                }
                None => None,
            }
        } else {
            let progress = if name == "stabilise" {
                stabilise::progress(id)
            } else {
                track::progress(id)
            };
            match progress {
                Some(track::Progress::Queued | track::Progress::Solving) => Some((0, 0)),
                Some(track::Progress::Tracking { done, total }) => Some((done, total)),
                Some(track::Progress::Done) => return Ok(()),
                Some(track::Progress::Cancelled) => return Err(ScriptError::Stopped),
                Some(track::Progress::Failed(e)) => return Err(ScriptError::Failed(e.to_string())),
                None => None,
            }
        };
        let (done, total) =
            step.ok_or_else(|| ScriptError::Failed(format!("{name} has no running job.")))?;
        if step != last && total != 0 {
            note!("{name} {done}/{total}");
        }
        last = step;
        std::thread::sleep(Duration::from_millis(100));
    }
}
