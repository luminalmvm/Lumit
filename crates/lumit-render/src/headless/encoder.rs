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
