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

#[frb(sync)]
pub fn export_resolved_bitrate(
    spec: BridgeExportSpec,
    width: u32,
    height: u32,
    fps: f64,
    frames: u32,
) -> i64 {
    crate::export::resolved_bitrate(&spec, (width, height), fps, frames)
}

#[frb(sync)]
pub fn export_spec_sample(
    spec: BridgeExportSpec,
    first: i64,
    end: i64,
    width: u32,
    height: u32,
    fps: f64,
    frames: u32,
) -> BridgeExportSpec {
    let rate = crate::export::resolved_bitrate(&spec, (width, height), fps, frames);
    let sample = export_spec_over(spec, first, end);
    if sample.max_bytes == 0 {
        return sample;
    }
    BridgeExportSpec {
        max_bytes: 0,
        bitrate_auto: rate == 0,
        bitrate_mbps: rate as f64 / 1e6,
        peak_mbps: 0.0,
        ..sample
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
