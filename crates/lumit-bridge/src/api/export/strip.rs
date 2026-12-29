use crate::api::{
    composition::CompositionReference, export::BridgeExportSpec, state::BridgeRenderedFrame,
    BridgeError,
};
use flutter_rust_bridge::frb;

#[frb(sync)]
pub fn export_spec_over(spec: BridgeExportSpec, first: i64, end: i64) -> BridgeExportSpec {
    BridgeExportSpec {
        range_start_frame: first,
        range_end_frame: end,
        ..spec
    }
}

impl CompositionReference {
    pub fn export_still(
        &self,
        frame: u64,
        max_edge: u32,
    ) -> Result<Option<BridgeRenderedFrame>, BridgeError> {
        if crate::turns::is_playing() || crate::export::export_running() {
            return Ok(None);
        }
        let held = crate::render::held_still(&self.document()?, self.id(), frame, max_edge);
        if let Some((width, height, rgba)) = held {
            return Ok(Some(BridgeRenderedFrame {
                frame,
                width,
                height,
                rgba,
            }));
        }
        self.thumbnail(frame, max_edge)
    }
}
