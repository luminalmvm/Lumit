use std::sync::Arc;

use lumit_core::model::Document;
use uuid::Uuid;

use super::{HeadlessRenderer, Present};
use crate::plan::Quality;

impl HeadlessRenderer {
    /// [`Self::render_preview`] at sixteen bits a channel: the same walk, the
    /// same colour, read back as `0..=65535` codes instead of bytes — what a
    /// sixteen-bit export packs (docs/06 §7.4).
    ///
    /// No `scale`: the only caller is the export, which always wants the comp's
    /// own raster and does its own crop and letterbox afterwards.
    pub fn render_preview16(
        &mut self,
        doc: &Arc<Document>,
        comp_id: Uuid,
        frame: u64,
        quality: Quality,
    ) -> Result<(Vec<u16>, u32, u32), String> {
        let (pending, cw, ch) =
            self.start_preview_wide(doc, comp_id, frame, quality, Present::Rgba16)?;
        self.finish_preview16(pending).map(|px| (px, cw, ch))
    }

    /// The composite as **scene-linear floats**, four per pixel — what an
    /// OpenEXR export writes (docs/06 §7.4a).
    ///
    /// Not a display: no view transform, no encoding curve, no clamp. A value
    /// four times white comes back as four, which is the whole reason the
    /// format is worth writing. A `quality` below full composites smaller,
    /// and the size returned is the picture's own.
    pub fn render_preview_linear(
        &mut self,
        doc: &Arc<Document>,
        comp_id: Uuid,
        frame: u64,
        quality: Quality,
    ) -> Result<(Vec<f32>, u32, u32), String> {
        self.whole(|r| {
            let (pending, w, h) =
                r.start_preview_wide(doc, comp_id, frame, quality, Present::LinearF32)?;
            r.finish_preview_linear(pending).map(|px| (px, w, h))
        })
    }

    pub(crate) fn start_preview_wide(
        &mut self,
        doc: &Arc<Document>,
        comp_id: Uuid,
        frame: u64,
        quality: Quality,
        present: Present,
    ) -> Result<(lumit_gpu::PendingWide, u32, u32), String> {
        let (shown, cw, ch) =
            self.preview_display_texture_fmt(doc, comp_id, frame, quality, present)?;
        let Some(parts) = self.parts.as_ref() else {
            return Err("headless preview: renderer is unavailable after an earlier fault".into());
        };
        let (w, h) = match present {
            Present::LinearF32 => (shown.width(), shown.height()),
            _ => (cw, ch),
        };
        let spare = self.spare_readback.take();
        parts
            .colour
            .start_wide(&self.gpu, &shown, spare)
            .map(|pending| (pending, w, h))
            .map_err(|e| format!("headless preview: {e}"))
    }

    pub(crate) fn finish_preview16(
        &mut self,
        mut pending: lumit_gpu::PendingWide,
    ) -> Result<Vec<u16>, String> {
        let px = pending.codes(&self.gpu);
        self.spare_readback = pending.into_spare(&self.gpu);
        px.map_err(|e| format!("headless preview: {e}"))
    }

    pub(crate) fn finish_preview_linear(
        &mut self,
        mut pending: lumit_gpu::PendingWide,
    ) -> Result<Vec<f32>, String> {
        let px = pending.floats(&self.gpu);
        self.spare_readback = pending.into_spare(&self.gpu);
        px.map_err(|e| format!("headless preview: {e}"))
    }
}
