use flutter_rust_bridge::frb;
use lumit_core::connections::{computer, key};
use lumit_core::model::{Document, MediaRef, ProjectItem};
use lumit_project::connections;
use lumit_render::colour::computers_waiting;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use uuid::Uuid;

use super::project::ProjectReference;
use super::state::{LumitBridgeState, ScopedChange, STREAMS};
use super::BridgeError;

#[frb(non_opaque)]
pub struct BridgeConnection {
    pub name: String,
    pub location: String,
    pub count: u32,
}

pub fn known_computers() -> Vec<String> {
    connections::known()
}

pub fn start_computers(chosen: Vec<String>) {
    let export = crate::export::defaults_get().folder;
    let plugins = lumit_project::plugins::PluginPrefs::load_default();
    let folders = plugins
        .extension_folders
        .iter()
        .chain(&plugins.audio_folders);
    let chosen = chosen.iter().chain([&export]).map(String::as_str);
    connections::start(chosen.chain(folders.filter_map(|folder| folder.to_str())));
}

pub fn forget_computer(name: String) -> Result<Vec<String>, BridgeError> {
    let list = connections::forget(&name).map_err(|_| BridgeError::WriteFailed)?;
    if let Some(project) = LumitBridgeState::get_current_project()? {
        invalidate(&project, HashMap::new())?;
    }
    Ok(list)
}

pub fn picked_files(paths: Vec<String>) -> Result<(), BridgeError> {
    if connections::picked(paths.iter().map(String::as_str)) {
        if let Some(project) = LumitBridgeState::get_current_project()? {
            let names: Vec<_> = paths
                .iter()
                .filter_map(|p| computer(p))
                .map(|c| key(&c.name))
                .collect();
            refresh(&project, &names)?;
        }
    }
    let files = paths.iter().map(Path::new);
    files.for_each(super::blender::picked);
    Ok(())
}

#[frb(sync)]
pub fn may_open(path: String) -> bool {
    lumit_core::connections::allowed(&path)
}

pub fn readable_files(paths: Vec<String>) -> Vec<String> {
    connections::known();
    let readable = |path: &String| lumit_media::is_file(Path::new(path));
    paths.into_iter().filter(readable).collect()
}

impl ProjectReference {
    pub fn connections(&self, item: Option<Uuid>) -> Result<Vec<BridgeConnection>, BridgeError> {
        let doc = self
            .state()?
            .read()
            .map_err(|_| BridgeError::ReadFailed)?
            .store
            .snapshot();
        let selected = match item {
            Some(id) => {
                let Some(ProjectItem::Footage(f)) = doc.item(id) else {
                    return Err(BridgeError::InvalidItem);
                };
                let Some(host) = computer(f.media.stored()) else {
                    return Ok(vec![]);
                };
                Some(key(&host.name))
            }
            None => None,
        };
        Ok(computers_waiting(&doc)
            .into_iter()
            .filter(|r| selected.as_ref().is_none_or(|s| *s == r.name))
            .map(|r| BridgeConnection {
                name: r.name,
                location: r.location,
                count: r.files.len() as u32,
            })
            .collect())
    }

    pub fn connect_computer(&self, name: String) -> Result<(), BridgeError> {
        let doc = self
            .state()?
            .read()
            .map_err(|_| BridgeError::ReadFailed)?
            .store
            .snapshot();
        let Some(request) = computers_waiting(&doc).into_iter().find(|r| r.name == name) else {
            return Ok(());
        };
        connections::picked(request.files.iter().map(String::as_str));
        refresh(self, &[name])
    }
}

fn refresh(project: &ProjectReference, names: &[String]) -> Result<(), BridgeError> {
    let state = project.state()?;
    let (doc, path) = {
        let state = state.read().map_err(|_| BridgeError::ReadFailed)?;
        (state.store.snapshot(), state.path.clone())
    };
    let root = path
        .as_deref()
        .and_then(Path::parent)
        .unwrap_or(Path::new(""));
    let names: HashSet<_> = names.iter().map(|name| key(name)).collect();
    let selected = |media: &MediaRef| {
        media.absolute_path.is_empty()
            && computer(media.stored()).is_some_and(|host| names.contains(&key(&host.name)))
    };
    let mut subset = Document::new();
    subset.id = doc.id;
    subset.items.extend(
        doc.items
            .iter()
            .filter(|item| matches!(item, ProjectItem::Footage(f) if selected(&f.media)))
            .cloned(),
    );
    subset.proxies.extend(
        doc.proxies
            .iter()
            .filter(|(_, p)| selected(&p.media))
            .map(|(id, p)| (*id, p.clone())),
    );
    subset.colour.config = doc.colour.config.clone().filter(&selected);
    let mut previous: HashMap<_, _> = subset
        .media_references_mut()
        .map(|(id, m)| (id, m.clone()))
        .collect();
    lumit_project::resolve_all_media(&mut subset, root, &[]);
    let changed = subset
        .media_references_mut()
        .filter_map(|(id, next)| {
            let before = previous.remove(&id)?;
            (before != *next).then(|| (id, (before, next.clone())))
        })
        .collect();
    invalidate(project, changed)
}

fn invalidate(
    project: &ProjectReference,
    changed: HashMap<Uuid, (MediaRef, MediaRef)>,
) -> Result<(), BridgeError> {
    let state = project.state()?;
    {
        let mut state = state.write().map_err(|_| BridgeError::WriteFailed)?;
        state.store.update_media(changed);
        state.media.clear();
        crate::project_cache::point_bakes_at(&state);
        #[cfg(feature = "media")]
        crate::audio::revised(&state.store.snapshot());
    }
    crate::probe::clear();
    notify(project);
    Ok(())
}

pub(super) fn notify(project: &ProjectReference) {
    let stream = STREAMS
        .read()
        .ok()
        .and_then(|streams| streams.get(&project.id).cloned());
    if let Some(stream) = stream {
        let _ = stream.add(ScopedChange {
            project: project.clone(),
            item: None,
            layer: None,
            items: true,
            touched: None,
            local: false,
            converted: None,
            autosave_failed: None,
        });
    }
}
