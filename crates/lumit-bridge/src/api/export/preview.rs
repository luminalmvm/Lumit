use crate::api::{
    composition::CompositionReference, export::BridgeExportSpec, state::BridgeRenderedFrame,
    BridgeError,
};
use flutter_rust_bridge::frb;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

static ACTIVE: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);

#[frb(sync)]
pub fn cancel_encoded_preview() {
    if let Ok(mut active) = ACTIVE.lock() {
        if let Some(old) = active.take() {
            old.store(true, Ordering::Release);
        }
    }
}

#[frb(non_opaque)]
pub struct BridgeExportMonitor {
    pub comp: Option<uuid::Uuid>,
    pub image: Option<BridgeRenderedFrame>,
}

pub fn export_monitor() -> BridgeExportMonitor {
    #[cfg(all(feature = "media", not(target_arch = "wasm32")))]
    {
        let (comp, picture) = lumit_render::export::preview::request();
        BridgeExportMonitor {
            comp,
            image: picture.map(|p| BridgeRenderedFrame {
                width: p.size.0,
                height: p.size.1,
                rgba: p.rgba,
                frame: p.frame,
            }),
        }
    }
    #[cfg(any(not(feature = "media"), target_arch = "wasm32"))]
    BridgeExportMonitor {
        comp: None,
        image: None,
    }
}

impl CompositionReference {
    pub fn encoded_preview(
        &self,
        spec: BridgeExportSpec,
        playback: bool,
    ) -> Result<Vec<BridgeRenderedFrame>, BridgeError> {
        #[cfg(all(feature = "media", not(target_arch = "wasm32")))]
        {
            if crate::export::export_running() {
                return Ok(Vec::new());
            }
            let mut spec = spec;
            let doc = self.document()?;
            let Some(comp) = doc.comp(self.id()) else {
                return Ok(Vec::new());
            };
            spec.include_audio = false;
            spec.also.clear();
            spec.stems = false;
            let leaf = crate::export::with_format_extension("frame", &spec.codec);
            let spec = crate::export::to_export_spec(&spec, comp.width, comp.height)
                .map_err(BridgeError::ExportFailed)?;
            let dir = std::env::temp_dir().join(format!("lumit-{}", uuid::Uuid::now_v7()));
            std::fs::create_dir(&dir).map_err(|e| BridgeError::ExportFailed(e.to_string()))?;
            let path = dir.join(leaf);
            let cancel = Arc::new(AtomicBool::new(false));
            if let Ok(mut active) = ACTIVE.lock() {
                if let Some(old) = active.replace(cancel.clone()) {
                    old.store(true, Ordering::Release);
                }
            }
            let stop = cancel.clone();
            let asked = crate::render::asked::Asked::until(self.project_id(), move || {
                stop.load(Ordering::Acquire)
            });
            let draw = |renderer: &mut lumit_render::headless::HeadlessRenderer| {
                if cancel.load(Ordering::Acquire) {
                    return None;
                }
                lumit_render::export::preview::sample(
                    renderer,
                    &doc,
                    self.id(),
                    &spec,
                    &path,
                    &cancel,
                )
                .ok()
            };
            let frames = asked.during(|| crate::render::with_ready(draw)).flatten();
            let decode = || -> Option<Vec<BridgeRenderedFrame>> {
                let frames = frames?;
                let total = frames.len();
                if cancel.load(Ordering::Acquire) {
                    return None;
                }
                let src = lumit_media::sequence::MediaSource::file(&path);
                let index = lumit_media::index::build_frame_index(&src).ok()?;
                let mut decoder = lumit_media::decode::VideoDecoder::open(&src, index).ok()?;
                if decoder.frame_count() < total {
                    return None;
                }
                let mut images = Vec::new();
                let first = if playback { 0 } else { total.saturating_sub(1) };
                let mut bytes = 0usize;
                for (n, at) in frames.into_iter().enumerate().skip(first) {
                    if cancel.load(Ordering::Acquire) {
                        return None;
                    }
                    if images
                        .last()
                        .is_some_and(|p: &BridgeRenderedFrame| p.frame == at)
                    {
                        continue;
                    }
                    let decoded = decoder.frame_rgba(n, None).ok()?;
                    let (width, height) = (decoded.width, decoded.height);
                    let rgba = crate::media::srgb8(decoded);
                    bytes = bytes.saturating_add(rgba.len());
                    images.push(BridgeRenderedFrame {
                        frame: at,
                        width,
                        height,
                        rgba,
                    });
                    if bytes >= 96 * 1024 * 1024 {
                        break;
                    }
                }
                Some(images)
            };
            let images = decode().unwrap_or_default();
            let _ = std::fs::remove_file(path);
            let _ = std::fs::remove_dir(dir);
            Ok(images)
        }
        #[cfg(any(not(feature = "media"), target_arch = "wasm32"))]
        {
            let _ = (spec, playback);
            Ok(Vec::new())
        }
    }
}
