use super::*;

impl HeadlessRenderer {
    pub(crate) fn render_for_encoder(
        &mut self,
        doc: &Arc<Document>,
        comp_id: Uuid,
        frame: u64,
        quality: Quality,
        pool: &lumit_media::encode::vulkan::ExportPool,
    ) -> Result<
        Result<lumit_media::encode::vulkan::ExportPicture, lumit_gpu::PendingReadback>,
        String,
    > {
        let texture = self.export_texture(doc, comp_id, frame, quality)?;
        use crate::export::preview;
        if preview::wanted() {
            let (w, h) = preview::size(texture.width(), texture.height());
            if let Some(parts) = self.parts.as_ref() {
                let thumb = parts.colour.display_scaled(
                    &self.gpu,
                    &texture,
                    w,
                    h,
                    lumit_gpu::DisplayParams::NEUTRAL,
                );
                if let Ok(rgba) = parts.colour.readback8(&self.gpu, &thumb) {
                    preview::publish(preview::Picture {
                        frame,
                        size: (w, h),
                        rgba,
                    });
                }
            }
        }
        match crate::vulkan_export::publish(&self.gpu, &texture, pool) {
            Ok(image) => Ok(Ok(image)),
            Err(_) => {
                let parts = self.parts.as_ref().ok_or("export renderer unavailable")?;
                Ok(Err(parts.colour.start_readback8_into(
                    &self.gpu,
                    &texture,
                    self.spare_readback.take(),
                )))
            }
        }
    }
}
