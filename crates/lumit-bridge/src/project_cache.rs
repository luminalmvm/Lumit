use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use crate::api::layer::LayerReference;
use crate::api::state::LumitBridgeState;
use crate::framecache::disk::Location;
use lumit_core::model::{CacheLocation, Document, EffectInstance};
use uuid::Uuid;

#[derive(PartialEq)]
struct Asked {
    epoch: u64,
    document: Uuid,
    chosen: Location,
    path: Option<PathBuf>,
}

#[derive(Default)]
pub(crate) struct KeptRoot {
    asked: Option<Asked>,
    root: Option<PathBuf>,
}

impl KeptRoot {
    pub(crate) fn root(
        &mut self,
        project: &LumitBridgeState,
        epoch: u64,
        location: &Location,
    ) -> Option<PathBuf> {
        let document = project.store.snapshot();
        let asked = Asked {
            epoch,
            document: document.id,
            chosen: chosen(&document, location),
            path: project.path.clone(),
        };
        if self.asked.as_ref() != Some(&asked) {
            let by_file = matches!(asked.chosen, Location::Custom(_));
            let there = || !by_file || asked.path.as_deref().is_none_or(Path::exists);
            let before = there();
            self.root = root(project, location);
            let found = before && there();
            self.asked = found.then_some(asked);
        }
        self.root.clone()
    }
}

fn chosen(document: &Document, location: &Location) -> Location {
    match document.cache_location.clone() {
        Some(CacheLocation::AppData) => Location::AppData,
        Some(CacheLocation::BesideProject) => Location::BesideProject,
        Some(CacheLocation::Custom { folder })
            if !folder.is_empty() && lumit_core::connections::allowed(&folder) =>
        {
            Location::Custom(PathBuf::from(folder))
        }
        // A custom location with no folder in it is not a location.
        Some(CacheLocation::Custom { .. }) => Location::AppData,
        None => location.clone(),
    }
}

/// The folder `project` caches in, for the application's `location`. The
/// project's own answer wins where it has one: a project told to cache on a
/// scratch drive, or beside itself, should do that whatever the application is
/// set to (docs/06 §5.4).
pub(crate) fn root(project: &LumitBridgeState, location: &Location) -> Option<PathBuf> {
    let document = project.store.snapshot();
    let (doc_id, path) = (document.id, project.path.clone());
    match chosen(&document, location) {
        Location::AppData => lumit_project::frame_cache_dir(doc_id),
        Location::BesideProject => match path.as_deref() {
            Some(path) => lumit_cache::disk::sidecar_root(path),
            None => lumit_project::frame_cache_dir(doc_id),
        },
        Location::Custom(root) => match path.as_deref() {
            Some(path) => lumit_cache::disk::cache_root_for(path, Some(&root)),
            None => Some(root.join(format!("{doc_id}-cache"))),
        },
    }
}

pub(crate) fn point_bakes_at(project: &LumitBridgeState) {
    let (_, location) = crate::framecache::disk::location();
    lumit_render::sim::bake::set_root(root(project, &location));
}

/// The last project's solves, simulations and stabilisations go, this one's
/// are read back, in that order, and bakes go to this project's folder from
/// now on.
pub(crate) fn project_changed(id: Uuid, solves: Vec<lumit_render::track::Job>) {
    lumit_render::sim::let_go();
    let project = crate::api::state::PROJECTS
        .read()
        .ok()
        .and_then(|p| p.get(&id).cloned());
    if let Some(project) = project {
        if let Ok(project) = project.read() {
            point_bakes_at(&project);
            lumit_render::stabilise::opened(&project.store.snapshot());
        }
    }
    lumit_render::track::clear();
    lumit_render::track::warm(solves);
}

pub(crate) fn press(
    project: &Arc<RwLock<LumitBridgeState>>,
    doc: Arc<Document>,
    comp: Uuid,
    layer: Uuid,
    effect: Uuid,
) -> lumit_render::track::Requested {
    if let Ok(project) = project.read() {
        point_bakes_at(&project);
    }
    lumit_render::sim::bake::press(doc, comp, layer, effect)
}

pub(crate) fn reading(
    layer: &LayerReference,
    item: &lumit_core::model::Layer,
    inst: &EffectInstance,
    effect: Uuid,
) -> Option<(u32, u32)> {
    use lumit_core::fx::effects::bake_points;
    let project = layer.project().ok()?;
    let doc = project.read().ok()?.store.snapshot();
    if matches!(inst.effect.match_name.as_str(), "particulate" | "smoke") {
        return lumit_render::sim::bake::status(&doc, layer.comp_id, layer.layer_id, effect);
    }
    if inst.effect.match_name != bake_points::MATCH_NAME {
        return None;
    }
    let baked = bake_points::usable(&doc, doc.comp(layer.comp_id)?, item, inst)?;
    Some((
        u32::try_from(baked.frames.len()).unwrap_or(u32::MAX),
        baked.span,
    ))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use lumit_core::ops::Op;
    use lumit_project::connections::{forget, picked};

    #[test]
    fn connecting_moves_a_project_cache_without_opening_the_project_again() {
        let folder = r"\\scratch.invalid\cache";
        let project = LumitBridgeState::new_project(None).unwrap();
        let state = project.state().unwrap();
        let state = state.read().unwrap();
        let location = Some(CacheLocation::Custom {
            folder: folder.into(),
        });
        state
            .store
            .commit(Op::SetCacheLocation { location })
            .unwrap();
        let mut kept = KeptRoot::default();
        let mut away = || {
            let root = kept.root(&state, 0, &Location::AppData).unwrap();
            root.starts_with(folder)
        };
        assert!(!away());
        picked([folder]).unwrap();
        assert!(away());
        forget("scratch.invalid").unwrap();
        assert!(!away());
    }
}
