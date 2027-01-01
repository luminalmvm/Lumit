use crate::api::{composition::CompositionReference, export::BridgeExportSpec, BridgeError};
use flutter_rust_bridge::frb;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, PoisonError,
};

#[frb(non_opaque)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BridgeExportForecast {
    pub bytes: Option<u64>,
    pub under: bool,
    pub seconds: Option<f64>,
    pub rough: bool,
}

#[frb(ignore)]
struct Sampling {
    stop: AtomicBool,
    drawing: AtomicBool,
}

static NOW: Mutex<Option<Arc<Sampling>>> = Mutex::new(None);

#[cfg(all(feature = "media", not(target_arch = "wasm32")))]
type Asked = (
    std::sync::Weak<lumit_core::model::Document>,
    uuid::Uuid,
    lumit_render::export::ExportSpec,
);

#[cfg(all(feature = "media", not(target_arch = "wasm32")))]
static FOUND: Mutex<Vec<(Asked, BridgeExportForecast)>> = Mutex::new(Vec::new());

#[cfg(all(feature = "media", not(target_arch = "wasm32")))]
const MOST_FOUND: usize = 64;

fn stop(only_drawing: bool) {
    let mut now = NOW.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(old) = now.take_if(|s| !only_drawing || s.drawing.load(Ordering::Acquire)) {
        old.stop.store(true, Ordering::Release);
    }
}

pub(crate) fn step_aside() {
    stop(true);
}

pub(crate) fn sampling() -> bool {
    let now = NOW.lock().unwrap_or_else(PoisonError::into_inner);
    now.as_ref()
        .is_some_and(|s| s.drawing.load(Ordering::Acquire))
}

#[frb(sync)]
pub fn cancel_export_forecast() {
    stop(false);
}

impl CompositionReference {
    #[cfg(all(feature = "media", not(target_arch = "wasm32")))]
    #[frb(ignore)]
    fn asked(
        &self,
        spec: &BridgeExportSpec,
    ) -> Result<Option<(Arc<lumit_core::model::Document>, Asked)>, BridgeError> {
        let doc = self.document()?;
        let Some(comp) = doc.comp(self.id()) else {
            return Ok(None);
        };
        let drawn = BridgeExportSpec {
            codec: spec.codec.trim_end_matches("_still").to_owned(),
            ..spec.clone()
        };
        let spec = crate::export::to_export_spec(&drawn, comp.width, comp.height)
            .map_err(BridgeError::ExportFailed)?;
        let asked = (Arc::downgrade(&doc), self.id(), spec);
        Ok(Some((doc, asked)))
    }

    #[frb(sync)]
    pub fn export_forecast_known(
        &self,
        spec: BridgeExportSpec,
    ) -> Result<Option<BridgeExportForecast>, BridgeError> {
        #[cfg(all(feature = "media", not(target_arch = "wasm32")))]
        {
            let Some((_, asked)) = self.asked(&spec)? else {
                return Ok(None);
            };
            let found = FOUND.lock().unwrap_or_else(PoisonError::into_inner);
            Ok(found
                .iter()
                .find(|(had, _)| had.0.ptr_eq(&asked.0) && (had.1, &had.2) == (asked.1, &asked.2))
                .map(|(_, found)| *found))
        }
        #[cfg(any(not(feature = "media"), target_arch = "wasm32"))]
        {
            let _ = spec;
            Ok(None)
        }
    }

    pub fn export_forecast(
        &self,
        spec: BridgeExportSpec,
    ) -> Result<Option<BridgeExportForecast>, BridgeError> {
        #[cfg(all(feature = "media", not(target_arch = "wasm32")))]
        {
            if crate::export::export_running() || crate::turns::is_playing() {
                return Ok(None);
            }
            let Some((doc, asked)) = self.asked(&spec)? else {
                return Ok(None);
            };
            let longer = self.export_forecast_known(spec)?.is_some_and(|f| f.rough);
            let dir = std::env::temp_dir().join(format!("lumit-{}", uuid::Uuid::now_v7()));
            std::fs::create_dir(&dir).map_err(|e| BridgeError::ExportFailed(e.to_string()))?;
            let sampling = Arc::new(Sampling {
                stop: AtomicBool::new(false),
                drawing: AtomicBool::new(false),
            });
            stop(false);
            *NOW.lock().unwrap_or_else(PoisonError::into_inner) = Some(sampling.clone());
            let stop = sampling.clone();
            let asking = crate::render::asked::Asked::until(self.project_id(), move || {
                stop.stop.load(Ordering::Acquire)
            });
            let draw = |renderer: &mut lumit_render::headless::HeadlessRenderer| {
                sampling.drawing.store(true, Ordering::Release);
                if sampling.stop.load(Ordering::Acquire) {
                    return Ok(None);
                }
                lumit_render::export::forecast::forecast(
                    renderer,
                    &doc,
                    asked.1,
                    &asked.2,
                    &dir,
                    longer,
                    &sampling.stop,
                )
            };
            let found = asking.during(|| crate::render::with_ready(draw));
            sampling.drawing.store(false, Ordering::Release);
            let _ = std::fs::remove_dir_all(dir);
            if asking.unwanted() {
                return Ok(None);
            }
            let found = found
                .transpose()
                .map_err(BridgeError::ExportFailed)?
                .flatten()
                .map(|f| BridgeExportForecast {
                    bytes: f.bytes,
                    under: f.under,
                    seconds: f.seconds,
                    rough: f.rough,
                });
            if let Some(found) = found {
                let mut kept = FOUND.lock().unwrap_or_else(PoisonError::into_inner);
                kept.retain(|(had, _)| {
                    had.0.ptr_eq(&asked.0) && (had.1, &had.2) != (asked.1, &asked.2)
                });
                kept.insert(0, (asked, found));
                kept.truncate(MOST_FOUND);
            }
            Ok(found)
        }
        #[cfg(any(not(feature = "media"), target_arch = "wasm32"))]
        {
            let _ = spec;
            Ok(None)
        }
    }
}
