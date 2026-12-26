use super::*;

impl HeadlessRenderer {
    #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
    pub fn present_prepared(
        &mut self,
        prepared: &PreparedFrame,
        view: u32,
    ) -> Result<SharedFrameInfo, String> {
        let token = self.publish_vulkan(prepared, view)?;
        let (width, height) = prepared.size();
        Ok(SharedFrameInfo {
            handle: token,
            width,
            height,
            format: "Vulkan",
        })
    }

    /// Render composition `comp_id` at integer `frame` into the Linux DMA-BUF GPU
    /// texture, returning its exported fd and DRM metadata
    /// ([`SharedFrameInfoLinux`]) — the Linux sibling of [`Self::render_to_shared`].
    /// The frame never leaves the graphics card: it is composited and
    /// display-encoded by the same interactive path (so it shares the drag fast
    /// path), then copied into the DMA-BUF texture instead of being read back.
    ///
    /// The texture is created on the first call and re-used across frames (a
    /// stable fd); a comp of different dimensions re-creates it and reports the new
    /// fd. `Err` on an unknown comp, when wgpu is not on the Vulkan backend, when
    /// the external-memory extensions were not enabled, or any Vulkan failure — the
    /// bridge turns that into "no shared frame" and Dart falls back to read-back.
    #[cfg(all(target_os = "linux", feature = "shared-texture-linux"))]
    pub fn render_to_shared_dmabuf(
        &mut self,
        doc: &Arc<Document>,
        comp_id: Uuid,
        frame: u64,
        quality: Quality,
        cacheable: bool,
        view: u32,
    ) -> Result<SharedFrameInfoLinux, String> {
        let prepared = self.render_prepared(doc, comp_id, frame, quality, false, cacheable)?;
        self.present_prepared_dmabuf(&prepared, view)
    }

    #[cfg(all(target_os = "linux", feature = "shared-texture-linux"))]
    pub fn present_prepared_dmabuf(
        &mut self,
        prepared: &PreparedFrame,
        view: u32,
    ) -> Result<SharedFrameInfoLinux, String> {
        let shown = self.transfer_source(&prepared.texture);
        let (aw, ah) = prepared.size();
        // Re-create the DMA-BUF texture when it is missing or the size changed
        // (a comp resize or a tier change) — a new fd is reported then, which
        // the bridge relays so Dart re-registers.
        // Per size and reused — see `shared` for why re-creating churns
        // handles the frontend cannot keep up with.
        let found = self
            .shared_dmabuf
            .iter()
            .position(|(v, sh)| *v == view && sh.width == aw && sh.height == ah);
        match found {
            Some(i) => {
                let sh = self.shared_dmabuf.remove(i);
                self.shared_dmabuf.push(sh);
            }
            None => {
                let made = lumit_gpu::shared_linux::SharedDmabuf::new(&self.gpu, aw, ah)?;
                self.shared_dmabuf.push((view, made));
                self.trim_shared_pool();
            }
        }
        let target =
            self.shared_dmabuf.last().map(|(_, sh)| sh).ok_or_else(|| {
                "headless render: dmabuf texture missing after create".to_string()
            })?;
        target.present(&self.gpu, &shown);
        let info = target.info();
        Ok(SharedFrameInfoLinux {
            fd: info.fd,
            width: info.width,
            height: info.height,
            stride: info.stride,
            offset: info.offset,
            drm_fourcc: info.drm_fourcc,
            modifier: info.modifier,
            render_node: info.device.render.map(|node| (node.major, node.minor)),
            primary_node: info.device.primary.map(|node| (node.major, node.minor)),
        })
    }

    /// Render composition `comp_id` at integer `frame` into the macOS IOSurface
    /// texture, returning the surface's id and dimensions ([`SharedFrameInfo`])
    /// — the Metal sibling of the Windows [`Self::render_to_shared`]. The
    /// frame never leaves the graphics card: it is composited and display-encoded
    /// by the same interactive path (so it shares the drag fast path), then
    /// copied into the IOSurface-backed texture instead of being read back.
    ///
    /// The surface is created on the first call and re-used across frames (a
    /// stable id); a comp of different dimensions re-creates it and reports the
    /// new id. `Err` on an unknown comp, when wgpu is not on the Metal backend,
    /// or any IOSurface/Metal failure — the bridge turns that into "no shared
    /// frame" and the frame is dropped.
    #[cfg(all(target_os = "macos", feature = "shared-texture-macos"))]
    pub fn render_to_shared(
        &mut self,
        doc: &Arc<Document>,
        comp_id: Uuid,
        frame: u64,
        quality: Quality,
        cacheable: bool,
        view: u32,
    ) -> Result<SharedFrameInfo, String> {
        // BGRA, as on Windows: the consumer here is a `CVPixelBuffer` of type
        // `kCVPixelFormatType_32BGRA`, the one format Flutter's macOS texture
        // path accepts.
        let prepared = self.render_prepared(doc, comp_id, frame, quality, true, cacheable)?;
        self.present_prepared(&prepared, view)
    }

    #[cfg(all(target_os = "macos", feature = "shared-texture-macos"))]
    pub fn present_prepared(
        &mut self,
        prepared: &PreparedFrame,
        view: u32,
    ) -> Result<SharedFrameInfo, String> {
        let (aw, ah) = prepared.size();
        // Re-create the surface when it is missing or the size changed (a comp
        // resize or a tier change) — a new id is reported then, which the bridge
        // relays so Dart re-registers.
        // Per size and reused — see `shared`.
        let found = self
            .shared_iosurface
            .iter()
            .position(|(v, sh)| *v == view && sh.width == aw && sh.height == ah);
        match found {
            Some(i) => {
                let sh = self.shared_iosurface.remove(i);
                self.shared_iosurface.push(sh);
            }
            None => {
                let made = lumit_gpu::shared_metal::SharedIoSurface::new(&self.gpu, aw, ah)?;
                self.shared_iosurface.push((view, made));
                self.trim_shared_pool();
            }
        }
        let target = self
            .shared_iosurface
            .last()
            .map(|(_, sh)| sh)
            .ok_or_else(|| "headless render: iosurface missing after create".to_string())?;
        target.present_made(&self.gpu, &prepared.texture, prepared.handed.as_ref());
        Ok(SharedFrameInfo {
            handle: target.handle(),
            width: aw,
            height: ah,
            format: "rgba8888",
        })
    }

    /// Let go of whatever [`shared_pool_evictions`] says may go.
    ///
    /// One method for the platform pools because only one of them is
    /// compiled into any given build, and the rule they apply is the same one.
    #[cfg(any(
        all(target_os = "linux", feature = "shared-texture-linux"),
        all(target_os = "macos", feature = "shared-texture-macos")
    ))]
    pub(super) fn trim_shared_pool(&mut self) {
        #[cfg(all(target_os = "linux", feature = "shared-texture-linux"))]
        {
            let entries: Vec<(u32, u32, u32)> = self
                .shared_dmabuf
                .iter()
                .map(|(v, sh)| (*v, sh.width, sh.height))
                .collect();
            for i in shared_pool_evictions(&entries).into_iter().rev() {
                self.shared_dmabuf.remove(i);
            }
        }
        #[cfg(all(target_os = "macos", feature = "shared-texture-macos"))]
        {
            let entries: Vec<(u32, u32, u32)> = self
                .shared_iosurface
                .iter()
                .map(|(v, sh)| (*v, sh.width, sh.height))
                .collect();
            for i in shared_pool_evictions(&entries).into_iter().rev() {
                self.shared_iosurface.remove(i);
            }
        }
    }

    /// Drop every pooled target belonging to `view` — what a Viewer view being
    /// closed costs. The handles go with them, which is what the frontend's
    /// unregister is already doing on its own side.
    ///
    /// **Always here, and empty where there is no zero-copy path** (the rule
    /// docs/17 sets for the bridge surface: a call never disappears with a
    /// feature, its body degrades). A build with no shared textures holds no
    /// pools, so a view closing costs nothing and the caller needs no cfg of
    /// its own.
    #[cfg_attr(
        not(any(
            all(windows, feature = "desktop-vulkan"),
            all(target_os = "linux", feature = "shared-texture-linux"),
            all(target_os = "macos", feature = "shared-texture-macos")
        )),
        allow(unused_variables)
    )]
    pub fn drop_view_targets(&mut self, view: u32) {
        #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
        self.vulkan_viewers.remove(&view);
        #[cfg(all(target_os = "linux", feature = "shared-texture-linux"))]
        self.shared_dmabuf.retain(|(v, _)| *v != view);
        #[cfg(all(target_os = "macos", feature = "shared-texture-macos"))]
        self.shared_iosurface.retain(|(v, _)| *v != view);
    }
}
