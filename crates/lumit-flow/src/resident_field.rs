impl super::FlowEngine {
    pub fn field_texture(
        &mut self,
        ctx: &lumit_gpu::GpuContext,
        a: &wgpu::Texture,
        b: &wgpu::Texture,
        settings: &super::FlowSettings,
        turned: bool,
    ) -> Option<wgpu::Texture> {
        let texture = self
            .gpu
            .as_mut()?
            .field_texture(a, b, settings, turned)
            .ok()?;
        let (w, h) = settings.working_size(a.width() as usize, a.height() as usize);
        ctx.charge_vram(
            w as u64 * h as u64 * 4
                + lumit_gpu::texture_bytes(texture.format(), texture.width(), texture.height()),
        );
        Some(texture)
    }
}
