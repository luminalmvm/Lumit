use super::{HeadlessRenderer, PreparedFrame};

impl HeadlessRenderer {
    pub fn render_scope(
        &self,
        rgba: &[u8],
        width: u32,
        height: u32,
        kinds: &[u32],
        colours: [[u8; 3]; 5],
    ) -> Result<Vec<Vec<u8>>, String> {
        let kinds = scope_kinds(kinds)?;
        self.scope
            .trace_rgba8(&self.gpu, &kinds, colours.into(), rgba, width, height)
            .map_err(|e| e.to_string())
    }

    pub fn trace_prepared(
        &self,
        prepared: &PreparedFrame,
        kinds: &[u32],
        colours: [[u8; 3]; 5],
    ) -> Result<Vec<Vec<u8>>, String> {
        self.trace_texture(&prepared.texture, kinds, colours)
    }

    pub fn trace_frame_texture(
        &self,
        key: u128,
        bgra: bool,
        kinds: &[u32],
        colours: [[u8; 3]; 5],
    ) -> Option<Result<Vec<Vec<u8>>, String>> {
        let held = self.frame_textures.peek(&(key, bgra))?;
        Some(self.trace_texture(&held.texture, kinds, colours))
    }

    pub fn start_prepared_trace(
        &self,
        prepared: &PreparedFrame,
        kinds: &[u32],
        colours: [[u8; 3]; 5],
        then: impl FnOnce(Result<Vec<Vec<u8>>, String>) + Send + 'static,
    ) {
        match scope_kinds(kinds) {
            Ok(kinds) => self.scope.start_trace(
                &self.gpu,
                &kinds,
                colours.into(),
                &prepared.texture,
                prepared.size(),
                move |traces| then(traces.map_err(|e| e.to_string())),
            ),
            Err(unknown) => then(Err(unknown)),
        }
    }

    fn trace_texture(
        &self,
        texture: &wgpu::Texture,
        kinds: &[u32],
        colours: [[u8; 3]; 5],
    ) -> Result<Vec<Vec<u8>>, String> {
        let kinds = scope_kinds(kinds)?;
        self.gpu.flush();
        self.scope
            .trace(
                &self.gpu,
                &kinds,
                colours.into(),
                texture,
                texture.width(),
                texture.height(),
            )
            .map_err(|e| e.to_string())
    }

    #[must_use]
    pub fn frame_texture_size(&self, key: u128, bgra: bool) -> Option<(u32, u32)> {
        let held = self.frame_textures.peek(&(key, bgra))?;
        Some((held.texture.width(), held.texture.height()))
    }

    #[must_use]
    pub fn read_back_frame_region(
        &self,
        key: u128,
        bgra: bool,
        (x, y, width, height): (u32, u32, u32, u32),
    ) -> Option<Vec<u8>> {
        let held = self.frame_textures.peek(&(key, bgra))?;
        #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
        if self.viewer_readers.contains(&held.texture) {
            let colour = &self.parts.as_ref()?.colour;
            let patch = colour.snapshot_region(&self.gpu, &held.texture, (x, y, width, height));
            return colour.readback8(&self.gpu, &patch).ok();
        }
        lumit_gpu::readback::read8(
            &self.gpu,
            &held.texture,
            wgpu::Origin3d { x, y, z: 0 },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        )
        .ok()
    }
}

fn scope_kinds(kinds: &[u32]) -> Result<Vec<lumit_gpu::scope::ScopeKind>, String> {
    kinds
        .iter()
        .map(|&k| lumit_gpu::scope::ScopeKind::from_code(k).ok_or(k))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|k| format!("headless scope: unknown kind {k}"))
}
