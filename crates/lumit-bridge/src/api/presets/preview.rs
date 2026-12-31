use super::BridgeError;
use crate::api::{
    composition::{BridgeCompSettings, CompositionReference},
    cut::{EditPreview, FrameEdit},
    project::ProjectReference,
    state::{
        lookup::{self, State},
        BridgeRenderedFrame, LumitBridgeState,
    },
    worker_thread::WorkerRequest,
};
use flutter_rust_bridge::frb;
use lumit_cache::disk::{DiskCache, Parked};
use lumit_core::{model::Document, store::DocumentStore};
use std::sync::{Arc, Mutex, RwLock};
use uuid::Uuid;

#[frb(opaque)]
pub struct PresetStage {
    id: Uuid,
    state: Arc<State>,
    origin: Option<(Uuid, Uuid, u64)>,
}

impl Drop for PresetStage {
    fn drop(&mut self) {
        lookup::detach(self.id);
    }
}

pub fn preset_stage(source: Option<CompositionReference>) -> Result<PresetStage, BridgeError> {
    let (doc, path, origin) = if let Some(comp) = source {
        let state = comp.project()?;
        let (snapshot, path, revision) = {
            let state = state.read().map_err(|_| BridgeError::ReadFailed)?;
            let (snapshot, revision) = state.store.snapshot_and_revision();
            (snapshot, state.path.clone(), revision)
        };
        (
            Document::clone(&snapshot),
            path,
            Some((comp.project_id(), comp.id(), revision)),
        )
    } else {
        (Document::new(), None, None)
    };
    let id = Uuid::now_v7();
    let state = Arc::new(RwLock::new(LumitBridgeState {
        store: Arc::new(DocumentStore::new(doc)),
        saved_revision: 0,
        path,
        media: crate::media::MediaCache::default(),
        journal: Arc::new(Mutex::new(None)),
        auto_pack_here: false,
        sender: None,
        colour: Mutex::default(),
    }));
    lookup::attach(id, &state, origin.is_none())?;
    Ok(PresetStage { id, state, origin })
}

#[frb(non_opaque)]
pub enum PresetScene {
    Picture,
    Transition,
    Text,
    Graph,
}

fn plate(second: bool) -> Result<String, BridgeError> {
    let (leaf, bytes): (&str, &[u8]) = if second {
        (
            "stack.png",
            include_bytes!("../../../../../web/src/assets/projects/stack.png"),
        )
    } else {
        (
            "plate.jpg",
            include_bytes!("../../../../../web-docs/src/assets/effect-plate.jpg"),
        )
    };
    let folder = lumit_project::cache_dir()
        .ok_or(BridgeError::WriteFailed)?
        .join("preset-scenes");
    let file = folder.join(leaf);
    if !std::fs::metadata(&file).is_ok_and(|m| m.len() == bytes.len() as u64) {
        std::fs::create_dir_all(&folder).map_err(|_| BridgeError::WriteFailed)?;
        std::fs::write(&file, bytes).map_err(|_| BridgeError::WriteFailed)?;
    }
    Ok(file.to_string_lossy().into_owned())
}

impl PresetStage {
    #[frb(sync)]
    pub fn handle(&self) -> ProjectReference {
        ProjectReference::new(self.id)
    }

    pub fn scene(&self, kind: PresetScene) -> Result<CompositionReference, BridgeError> {
        if let Some((_, id, _)) = self.origin {
            return Ok(CompositionReference::new(self.id, id));
        }
        let project = self.handle();
        let settings = BridgeCompSettings {
            width: 1920,
            height: 1080,
            fps_num: 30,
            fps_den: 1,
            ..BridgeCompSettings::defaults()
        };
        if matches!(kind, PresetScene::Graph) {
            return project.new_node_graph(settings.name.clone(), Some(settings));
        }
        let comp = project.new_composition(settings.name.clone(), Some(settings))?;
        if matches!(kind, PresetScene::Text) {
            let sheet = comp.composition()?;
            let starter = crate::api::composition::text::starter(&sheet, String::new());
            let lumit_core::model::LayerKind::Text { mut document } = starter.kind else {
                return Err(BridgeError::NotText);
            };
            document.paragraph.align = lumit_core::text::TextAlign::Centre;
            document.paragraph.vertical = lumit_core::text::orientation::VerticalAlign::Bottom;
            let look = crate::api::assets::BridgeTextDocument::read(
                &document,
                lumit_core::time::Rational::ZERO,
            );
            crate::captioning::make::from_bytes(
                &comp,
                "sample.vtt",
                b"WEBVTT\n\n00:00:00.000 --> 00:00:02.000\nLumit <00:00:00.700>in <00:00:01.100>motion\n",
                "Lumit".into(),
                (look, None),
            )?;
        } else {
            let first = project.import_footage(plate(false)?)?;
            if matches!(kind, PresetScene::Transition) {
                let other = project.import_footage(plate(true)?)?;
                let row = comp.add_sequence_layer(None)?;
                for (footage, at) in [(&first, 0), (&other, 30)] {
                    let result = comp.cut_place(
                        Some(row.clone()),
                        footage,
                        super::BridgeRational { num: 0, den: 1 },
                        super::BridgeRational { num: 1, den: 1 },
                        at,
                        false,
                        false,
                        None,
                    )?;
                    if !matches!(result, crate::api::cut::BridgeCutResult::Done) {
                        return Err(BridgeError::InvalidLayer);
                    }
                }
            } else {
                comp.add_footage_layer(&first, None, None)?;
            }
        }
        Ok(comp)
    }

    #[frb(sync)]
    pub fn show(&self, frame: u64, scale: f32) -> Result<(), BridgeError> {
        let (project, id, revision) = self.origin.ok_or(BridgeError::InvalidProject)?;
        let comp = CompositionReference::new(project, id);
        let document = self
            .state
            .read()
            .map_err(|_| BridgeError::ReadFailed)?
            .store
            .snapshot();
        comp.dispatch(WorkerRequest::RenderEditPreview(EditPreview {
            comp: comp.clone(),
            frame,
            scale,
            revision,
            action: FrameEdit::Properties(document),
        }))
    }
}

#[frb(ignore)]
pub(crate) struct PreviewCache {
    folder: &'static str,
    most: u64,
    open: Mutex<Option<DiskCache>>,
}

#[frb(ignore)]
impl PreviewCache {
    pub(crate) const fn new(folder: &'static str, most: u64) -> Self {
        Self {
            folder,
            most,
            open: Mutex::new(None),
        }
    }

    pub(crate) fn name(parts: &[&[u8]]) -> u128 {
        let mut digest = blake3::Hasher::new();
        digest.update(env!("CARGO_PKG_VERSION").as_bytes());
        for part in parts {
            digest.update(part);
        }
        let mut bytes = [0; 16];
        bytes.copy_from_slice(&digest.finalize().as_bytes()[..16]);
        u128::from_le_bytes(bytes)
    }

    fn root(&self) -> Option<std::path::PathBuf> {
        Some(lumit_project::cache_dir()?.join(self.folder))
    }

    fn with<T>(&self, f: impl FnOnce(&mut DiskCache) -> T) -> Option<T> {
        let root = self.root()?;
        let limit = crate::framecache::disk::budget().min(self.most);
        if limit == 0 {
            return None;
        }
        let mut slot = self.open.lock().ok()?;
        let cache = slot.get_or_insert_with(|| DiskCache::open(root, limit));
        cache.set_cap(limit);
        Some(f(cache))
    }

    pub(crate) fn load(&self, hash: u128) -> Option<BridgeRenderedFrame> {
        let kept = self.with(|cache| cache.load(hash))??;
        Some(BridgeRenderedFrame {
            frame: 0,
            width: kept.width,
            height: kept.height,
            rgba: kept.bytes,
        })
    }

    pub(crate) fn store(&self, cleared: u64, picture: Parked<'_>) {
        self.with(|cache| {
            if cleared == crate::framecache::disk::clears() {
                cache.store(picture);
            }
        });
    }

    pub(crate) fn clear(&self) {
        let Ok(mut open) = self.open.lock() else {
            return;
        };
        if let Some(cache) = open.as_mut() {
            cache.clear();
        } else if let Some(root) = self.root() {
            DiskCache::open(root, 0).clear();
        }
    }
}

static CACHE: PreviewCache = PreviewCache::new("preset-previews", 128 << 20);

#[frb(ignore)]
pub(crate) fn clear() {
    CACHE.clear();
    super::models::clear();
}

pub fn preset_image(
    key: String,
    frame: u64,
    edge: u32,
    scene: Option<CompositionReference>,
) -> Result<Option<BridgeRenderedFrame>, BridgeError> {
    let edge = if edge == 0 { 0 } else { edge.clamp(64, 1920) };
    let hash = PreviewCache::name(&[&frame.to_le_bytes(), &edge.to_le_bytes(), key.as_bytes()]);
    if let Some(kept) = CACHE.load(hash) {
        return Ok(Some(BridgeRenderedFrame { frame, ..kept }));
    }
    let Some(comp) = scene else {
        return Ok(None);
    };
    if !lookup::sample(comp.project_id()) {
        return Err(BridgeError::InvalidProject);
    }
    let clear = crate::framecache::disk::clears();
    let document = comp
        .project()?
        .read()
        .map_err(|_| BridgeError::ReadFailed)?
        .store
        .snapshot();
    let alpha = crate::render::PreviewAlpha::Premultiplied;
    let asked = crate::render::asked::Asked::by(comp.project_id());
    let draw = || crate::render::preset_picture(&document, comp.id(), frame, edge, alpha);
    let picture = asked
        .during(draw)
        .map(|(rgba, width, height)| BridgeRenderedFrame {
            frame,
            width,
            height,
            rgba,
        });
    if let Some(p) = &picture {
        CACHE.store(
            clear,
            Parked {
                hash,
                width: p.width,
                height: p.height,
                bytes: &p.rgba,
                bgra: false,
                cost_ms: 1,
                scale_q: 1000,
            },
        );
    }
    Ok(picture)
}
