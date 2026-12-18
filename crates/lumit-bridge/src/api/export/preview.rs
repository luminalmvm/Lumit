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
    pub running: bool,
    pub image: Option<BridgeRenderedFrame>,
}

pub fn export_monitor() -> BridgeExportMonitor {
    #[cfg(all(feature = "media", not(target_arch = "wasm32")))]
    if crate::export::export_running() {
        return BridgeExportMonitor {
            running: true,
            image: lumit_render::export::preview::request().map(|p| BridgeRenderedFrame {
                width: p.size.0,
                height: p.size.1,
                rgba: p.rgba,
                frame: p.frame,
            }),
        };
    }
    BridgeExportMonitor {
        running: false,
        image: None,
    }
}

impl CompositionReference {
    pub fn encoded_preview(
        &self,
        spec: BridgeExportSpec,
        max_edge: u32,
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
            let frame = spec.range_end_frame.saturating_sub(1).max(0) as u64;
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
            let (start, end) = lumit_render::export::frame_span(comp, &spec);
            let rate = comp.frame_rate.fps().max(1.0);
            let output = spec.fps.unwrap_or(rate).clamp(1.0, 1000.0);
            let cap = if playback { 640 } else { 4096 };
            let edge = max_edge.clamp(1, cap);
            let count = crate::render::with_ready(|renderer| {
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
            })
            .flatten();
            let decode = || -> Option<Vec<BridgeRenderedFrame>> {
                let total = count?;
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
                for n in first..total {
                    if cancel.load(Ordering::Acquire) {
                        return None;
                    }
                    let at = if playback {
                        (start + ((n as f64) * rate / output).round() as usize)
                            .min(end.saturating_sub(1)) as u64
                    } else {
                        frame
                    };
                    if images
                        .last()
                        .is_some_and(|p: &BridgeRenderedFrame| p.frame == at)
                    {
                        continue;
                    }
                    let decoded = decoder.frame_rgba(n, Some(edge)).ok()?;
                    let (width, height, rgba) = crate::media::downscale_to_max_edge(
                        decoded.width,
                        decoded.height,
                        &crate::media::srgb8(decoded),
                        edge,
                    );
                    images.push(BridgeRenderedFrame {
                        frame: at,
                        width,
                        height,
                        rgba,
                    });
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
            let _ = (spec, max_edge, playback);
            Ok(Vec::new())
        }
    }
}
