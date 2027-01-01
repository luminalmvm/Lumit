use crate::api::{
    composition::CompositionReference, export::BridgeExportSpec, footage::FootageReference,
    BridgeError,
};
use crate::export::check::Asked;
use flutter_rust_bridge::frb;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, PoisonError,
};
use uuid::Uuid;

static LOOKING: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);

fn stop_looking(next: Option<Arc<AtomicBool>>) {
    let mut looking = LOOKING.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(old) = std::mem::replace(&mut *looking, next) {
        old.store(true, Ordering::Release);
    }
}

#[frb(sync)]
pub fn cancel_export_see_through() {
    stop_looking(None);
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeExportFaults {
    pub missing: Vec<FootageReference>,
    pub missing_name: String,
    pub solo: u32,
    pub muted: Vec<Uuid>,
    pub silent: bool,
    pub shows_from: u32,
    pub shows_to: u32,
    pub there: Option<String>,
    pub own: bool,
    pub free: Option<String>,
    pub room: Option<f64>,
}

impl Default for BridgeExportFaults {
    fn default() -> Self {
        Self {
            missing: Vec::new(),
            missing_name: String::new(),
            solo: 0,
            muted: Vec::new(),
            silent: false,
            shows_from: 0,
            shows_to: u32::MAX,
            there: None,
            own: false,
            free: None,
            room: None,
        }
    }
}

impl CompositionReference {
    pub fn export_faults(
        &self,
        spec: BridgeExportSpec,
        path: String,
        except: Option<u32>,
    ) -> Result<BridgeExportFaults, BridgeError> {
        Ok(Asked {
            project: self.project,
            doc: self.document()?,
            comp: self.id,
            spec: &spec,
        }
        .faults(&path, except))
    }

    pub fn export_see_through(
        &self,
        spec: BridgeExportSpec,
        frame: u32,
    ) -> Result<bool, BridgeError> {
        let gone = Arc::new(AtomicBool::new(false));
        stop_looking(Some(gone.clone()));
        let stop = move || gone.load(Ordering::Acquire);
        let asking = crate::render::asked::Asked::until(self.project, stop);
        let asked = Asked {
            project: self.project,
            doc: self.document()?,
            comp: self.id,
            spec: &spec,
        };
        let quiet = || {
            !crate::export::export_running() && !crate::turns::is_playing() && !asking.unwanted()
        };
        let seen = asking.during(|| asked.see_through(frame, quiet));
        if asking.unwanted() {
            return Err(BridgeError::ReadFailed);
        }
        Ok(seen)
    }
}
