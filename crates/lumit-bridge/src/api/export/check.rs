use crate::api::{
    composition::CompositionReference, export::BridgeExportSpec, footage::FootageReference,
    BridgeError,
};
use crate::export::check::Asked;
use flutter_rust_bridge::frb;
use uuid::Uuid;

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
        if crate::export::export_running() {
            return Ok(false);
        }
        let doc = self.document()?;
        let asked = Asked {
            project: self.project,
            doc,
            comp: self.id,
            spec: &spec,
        };
        let Some((doc, _)) = asked.delivered() else {
            return Ok(false);
        };
        let longest = doc
            .comp(self.id)
            .map_or(1, |c| c.width.max(c.height).max(1));
        let scale = (128.0 / longest as f32).min(1.0);
        let small = crate::render::thumbnail(&doc, self.id, u64::from(frame), scale);
        Ok(small.is_some_and(|(rgba, ..)| rgba.chunks_exact(4).any(|px| px[3] < 250)))
    }
}
