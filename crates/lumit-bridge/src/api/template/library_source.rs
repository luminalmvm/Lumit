use crate::api::{
    effect::BridgeRational,
    footage::BridgeMediaInfo,
    project::ProjectReference,
    streams::BridgeStreamsArrival,
    worker_thread::{RenderItemRequest, WorkerRequest},
    BridgeError,
};
use crate::scratch::ScratchOf;
use flutter_rust_bridge::frb;
use lumit_core::model::Document;
use std::sync::Arc;
use uuid::Uuid;

#[frb(non_opaque)]
pub struct BridgeLibraryPreview {
    pub facts: BridgeMediaInfo,
    pub source: LibrarySource,
}

#[frb(opaque)]
pub struct LibrarySource {
    project: ProjectReference,
    doc: Arc<Document>,
    id: Uuid,
    #[cfg(all(feature = "media", not(target_arch = "wasm32")))]
    audio_id: Uuid,
    file: Option<String>,
    #[cfg(all(feature = "media", not(target_arch = "wasm32")))]
    streams: usize,
}

impl ProjectReference {
    pub fn preview_library_asset(
        &self,
        path: String,
        package: bool,
    ) -> Result<BridgeLibraryPreview, BridgeError> {
        let (doc, id, file, facts) = if package {
            let (doc, info) = super::library::opened(std::path::Path::new(&path))?;
            let c = doc.comp(info.comp).ok_or(BridgeError::InvalidComp)?;
            let facts = BridgeMediaInfo {
                width: c.width,
                height: c.height,
                fps_num: c.frame_rate.num(),
                fps_den: c.frame_rate.den(),
                duration: BridgeRational {
                    num: c.duration.0.num(),
                    den: c.duration.0.den(),
                },
                video_codec: None,
                audio_codec: None,
                channels: 0,
                sample_rate: 0,
                audio_streams: 0,
                is_still: false,
                start_frame: 0,
                start_drop_frame: false,
            };
            (doc, info.comp, None, facts)
        } else {
            open_file(&path)?
        };
        let source = LibrarySource {
            project: self.clone(),
            doc: Arc::new(doc),
            id,
            #[cfg(all(feature = "media", not(target_arch = "wasm32")))]
            audio_id: Uuid::now_v7(),
            file,
            #[cfg(all(feature = "media", not(target_arch = "wasm32")))]
            streams: facts.audio_streams as usize,
        };
        Ok(BridgeLibraryPreview { facts, source })
    }
}

type OpenFile = (Document, Uuid, Option<String>, BridgeMediaInfo);

#[cfg(feature = "media")]
fn open_file(path: &str) -> Result<OpenFile, BridgeError> {
    use crate::api::footage::{media_details, FootageReference};
    let item = ProjectReference::footage_from_disk(path)?;
    let src = FootageReference::source_at(None, &item).ok_or(BridgeError::MediaPathUnresolved)?;
    let probe = crate::probe::ensure_probed(&src).ok_or(BridgeError::InvalidItem)?;
    let rate = probe.video.as_ref().and_then(|v| {
        lumit_core::time::FrameRate::new(v.fps_num.try_into().ok()?, v.fps_den.try_into().ok()?)
            .ok()
    });
    let (frame, drop_frame) =
        crate::api::interpret::start_timecode(&item, &src, rate).unwrap_or_default();
    let facts = media_details(&probe, frame, drop_frame);
    let id = item.id;
    let mut doc = Document::new();
    doc.items
        .push(lumit_core::model::ProjectItem::Footage(item));
    Ok((
        doc,
        id,
        Some(src.path.to_string_lossy().into_owned()),
        facts,
    ))
}

#[cfg(not(feature = "media"))]
fn open_file(_: &str) -> Result<OpenFile, BridgeError> {
    Err(BridgeError::InvalidItem)
}

impl LibrarySource {
    #[frb(sync)]
    #[allow(clippy::too_many_arguments)]
    pub fn render_view(
        &self,
        frame: u64,
        scale: f32,
        width: u32,
        height: u32,
        rate_num: u32,
        rate_den: u32,
        frames: u64,
        view: u32,
    ) -> Result<(), BridgeError> {
        let state = self.project.state()?;
        let state = state.read().map_err(|_| BridgeError::ReadFailed)?;
        let sender = state
            .sender
            .as_ref()
            .ok_or(BridgeError::InvalidWorkerState)?;
        sender
            .send(WorkerRequest::RenderItem(RenderItemRequest {
                project: self.project.clone(),
                of: ScratchOf::Library {
                    doc: self.doc.clone(),
                    id: self.id,
                    package: self.file.is_none(),
                },
                effects: false,
                frame,
                scale,
                size: (width, height),
                rate: (rate_num, rate_den),
                frames,
                view,
            }))
            .map_err(|_| BridgeError::InvalidWorkerState)
    }

    #[frb(sync)]
    pub fn preview_audio_from(
        &self,
        start_seconds: f64,
        arrival: Option<BridgeStreamsArrival>,
    ) -> bool {
        #[cfg(all(feature = "media", not(target_arch = "wasm32")))]
        {
            if let Some(path) = &self.file {
                let sounds = arrival
                    .unwrap_or(BridgeStreamsArrival::First)
                    .sounds(self.streams);
                let places: Vec<_> = sounds.iter().flat_map(|s| s.places().to_vec()).collect();
                let sound = lumit_media::audio::SoundSource::streams_of(path, &places);
                crate::audio::preview::preview(self.audio_id, sound, start_seconds);
            } else {
                crate::audio::preview::composition(
                    self.audio_id,
                    self.id,
                    self.doc.clone(),
                    start_seconds,
                );
            }
            true
        }
        #[cfg(any(not(feature = "media"), target_arch = "wasm32"))]
        {
            let _ = (start_seconds, arrival);
            false
        }
    }
}
