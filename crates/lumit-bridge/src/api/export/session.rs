use crate::api::{composition::CompositionReference, BridgeError};
use crate::export::check::addon_missing;
use flutter_rust_bridge::frb;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BridgeExportPhase {
    Preparing,
    Checking,
    Mixing,
    Reusing,
    Exporting,
    Finalising,
}

#[frb(non_opaque)]
#[derive(Clone, Debug, PartialEq)]
pub struct BridgeExportActivity {
    pub phase: BridgeExportPhase,
    pub can_revise: bool,
    pub first: u64,
    pub end: u64,
    pub rate: f64,
    pub kept: u64,
    pub previous: u64,
    pub revision: u32,
    pub mixing: bool,
}

impl CompositionReference {
    #[frb(sync)]
    pub fn export_has_edits(&self, id: u32) -> Result<bool, BridgeError> {
        let project = self.project()?;
        let document = project
            .read()
            .map_err(|_| BridgeError::ReadFailed)?
            .store
            .snapshot();
        Ok(crate::export::driving::snapshots::has_edits(
            id, self.id, &document,
        ))
    }

    #[frb(sync)]
    pub fn restart_export(&self, id: u32) -> Result<bool, BridgeError> {
        let project = self.project()?;
        let document = project
            .read()
            .map_err(|_| BridgeError::ReadFailed)?
            .store
            .snapshot();
        let spec = super::export_queue_spec(id);
        if (spec.and_then(|spec| addon_missing(&document, self.id, &spec))).is_some() {
            return Err(BridgeError::AddonMissing);
        }
        Ok(crate::export::driving::snapshots::update_snapshot(
            id, self.id, document, true,
        ))
    }
}
