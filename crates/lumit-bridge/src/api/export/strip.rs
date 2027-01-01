use crate::api::{
    composition::CompositionReference, export::BridgeExportSpec, state::BridgeRenderedFrame,
    BridgeError,
};
use crate::render::asked;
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

#[frb(sync)]
pub fn cancel_export_still(ticket: u32) {
    asked::let_go(ticket);
}

impl CompositionReference {
    pub fn export_still(
        &self,
        frame: u64,
        max_edge: u32,
        ticket: u32,
    ) -> Result<Option<BridgeRenderedFrame>, BridgeError> {
        if crate::turns::is_playing() || crate::export::export_running() {
            return Ok(None);
        }
        let (doc, id) = (self.document()?, self.id());
        let comp = doc.comp(id).ok_or(BridgeError::InvalidComp)?;
        let longest = f64::from(comp.width.max(comp.height).max(1));
        let scale = (f64::from(max_edge.max(1)) / longest).clamp(1e-4, 1.0) as f32;
        let of = (id, frame, max_edge);
        let made = asked::once(self.project_id(), &doc, of, ticket, || {
            crate::render::held_still(&doc, id, frame, max_edge).or_else(|| {
                let (rgba, w, h) = crate::render::thumbnail(&doc, id, frame, scale)?;
                Some((w, h, rgba))
            })
        });
        Ok(made.map(|(width, height, rgba)| BridgeRenderedFrame {
            frame,
            width,
            height,
            rgba,
        }))
    }
}
