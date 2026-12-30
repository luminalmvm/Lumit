use super::*;

impl HeadlessRenderer {
    pub(crate) fn render_for_encoder(
        &mut self,
        doc: &Arc<Document>,
        comp_id: Uuid,
        frame: u64,
        quality: Quality,
        pool: &lumit_media::encode::vulkan::ExportPool,
        monitor: bool,
    ) -> Result<
        Result<
            (
                lumit_media::encode::vulkan::ExportPicture,
                Option<lumit_gpu::PendingReadback>,
            ),
            lumit_gpu::PendingReadback,
        >,
        String,
    > {
        let texture = self.export_texture(doc, comp_id, frame, quality)?;
        use crate::export::preview;
        let mut read = None;
        if monitor && preview::wanted() {
            let (w, h) = preview::size(texture.width(), texture.height());
            if let Some(parts) = self.parts.as_ref() {
                let thumb = parts.colour.display_scaled(
                    &self.gpu,
                    &texture,
                    w,
                    h,
                    lumit_gpu::DisplayParams::NEUTRAL,
                );
                read = Some(parts.colour.start_readback8_into(
                    &self.gpu,
                    &thumb,
                    self.spare_readback.take(),
                ));
            }
        }
        match crate::vulkan_export::publish(&self.gpu, &texture, pool) {
            Ok(image) => Ok(Ok((image, read))),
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
