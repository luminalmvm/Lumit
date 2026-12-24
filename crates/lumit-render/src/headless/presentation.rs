use super::*;

impl HeadlessRenderer {
    #[cfg(any(
        all(target_os = "macos", feature = "shared-texture-macos"),
        target_arch = "wasm32"
    ))]
    pub fn show_prepared(
        &mut self,
        prepared: &PreparedFrame,
        view: u32,
        then: impl FnOnce(SharedFrameInfo) + Send + 'static,
    ) -> Result<Showing, String> {
        then(self.present_prepared(prepared, view)?);
        Ok(Showing {})
    }

    #[must_use]
    pub fn shown(&self, showing: &Showing) -> bool {
        #[cfg(all(windows, feature = "shared-texture"))]
        return showing.on_card.done(&self.gpu);
        #[cfg(not(all(windows, feature = "shared-texture")))]
        {
            let _ = showing;
            true
        }
    }

    pub fn wait_until_shown(&self, showing: &Showing) {
        #[cfg(all(windows, feature = "shared-texture"))]
        showing.on_card.wait(&self.gpu);
        #[cfg(not(all(windows, feature = "shared-texture")))]
        let _ = showing;
    }

    /// Render composition `comp_id` at integer `frame` into the Windows shared
    /// GPU texture, returning its NT handle and dimensions
    /// ([`SharedFrameInfo`]) — the zero-copy sibling of [`Self::render_preview`].
    /// The frame never leaves the graphics card: it is composited and
    /// display-encoded by the identical interactive path, then copied GPU-to-GPU
    /// into the shared texture instead of being read back to the CPU.
    ///
    /// Because it shares that path it also shares the drag fast path: on the
    /// shipped Windows build, dragging a value re-composites and copies without
    /// decoding or reading anything back at all.
    ///
    /// The shared texture is created on the first call and re-used across frames
    /// (a stable handle); a comp of different dimensions re-creates it and reports
    /// the new handle. `Err` on an unknown comp, when wgpu is not on the D3D12
    /// backend, or any D3D interop failure — the bridge turns that into "no
    /// shared frame" and Dart falls back to the read-back path.
    #[cfg(all(windows, feature = "shared-texture"))]
    pub fn render_to_shared(
        &mut self,
        doc: &Arc<Document>,
        comp_id: Uuid,
        frame: u64,
        quality: Quality,
        cacheable: bool,
        view: u32,
    ) -> Result<SharedFrameInfo, String> {
        // BGRA, not the RGBA every other path uses: the shared texture's
        // consumer is ANGLE, which only opens BGRA share-handle surfaces.
        let prepared = self.render_prepared(doc, comp_id, frame, quality, true, cacheable)?;
        self.present_prepared(&prepared, view)
    }

    /// Show an already-rendered frame: copy it into the Windows shared texture
    /// and report the handle — the present half of [`Self::render_to_shared`].
    /// Cheap next to a render (one GPU-to-GPU copy), which is what lets the
    /// scheduler pace presents against the clock while renders run ahead.
    #[cfg(all(windows, feature = "shared-texture"))]
    pub fn present_prepared(
        &mut self,
        prepared: &PreparedFrame,
        view: u32,
    ) -> Result<SharedFrameInfo, String> {
        let info = self.target_for(prepared, view)?;
        self.shared_target()?.present(&self.gpu, &prepared.texture);
        Ok(info)
    }

    #[cfg(all(windows, feature = "shared-texture"))]
    pub fn show_prepared(
        &mut self,
        prepared: &PreparedFrame,
        view: u32,
        then: impl FnOnce(SharedFrameInfo) + Send + 'static,
    ) -> Result<Showing, String> {
        let info = self.target_for(prepared, view)?;
        let target = self.shared_target()?;
        let on_card = target.show(&self.gpu, &prepared.texture, move || then(info));
        Ok(Showing { on_card })
    }

    #[cfg(all(windows, feature = "shared-texture"))]
    fn target_for(
        &mut self,
        prepared: &PreparedFrame,
        view: u32,
    ) -> Result<SharedFrameInfo, String> {
        // The texture's ACTUAL dims — the comp size times the preview scale the
        // composite ran at. The registration sizes off them, so a coarser tier
        // shares a genuinely smaller texture; Dart stretches it into the same
        // Viewer rect, which is what makes the tier cheaper at all.
        let (aw, ah) = prepared.size();
        // Re-create the shared texture when it is missing or the size changed
        // (a comp resize or a tier change) — a new handle is reported then,
        // which the bridge relays so Dart re-registers.
        // Reuse the target for this size when we already hold one — the same
        // handle comes back, so Dart does not re-register and nothing has to be
        // bound afresh. Only a size never seen (or long unused) mints one.
        let found = self
            .shared
            .iter()
            .position(|(v, sh)| *v == view && sh.width == aw && sh.height == ah);
        match found {
            Some(i) => {
                // Most recently used last, so the eviction below takes the
                // size that has gone longest without a frame.
                let sh = self.shared.remove(i);
                self.shared.push(sh);
            }
            None => {
                let made = lumit_gpu::shared::SharedTexture::new(&self.gpu, aw, ah)?;
                self.shared.push((view, made));
                self.trim_shared_pool();
            }
        }
        let target = self.shared_target()?;
        Ok(SharedFrameInfo {
            handle: target.handle(),
            width: aw,
            height: ah,
            format: "rgba8888",
        })
    }

    #[cfg(all(windows, feature = "shared-texture"))]
    fn shared_target(&self) -> Result<&lumit_gpu::shared::SharedTexture, String> {
        self.shared
            .last()
            .map(|(_, sh)| sh)
            .ok_or_else(|| "headless render: shared texture missing after create".to_string())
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
        let shown = &prepared.texture;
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
        target.present(&self.gpu, shown);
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

    /// Acquire (or reuse) the Viewer target for `w × h` and report its handle,
    /// without rendering anything into it.
    ///
    /// Exists for the tests that pin the *handle churn* — how many distinct
    /// handles a run of presents hands out — which is the thing that crashed
    /// the compositor and is invisible to any assertion about pixels.
    #[cfg(all(windows, feature = "shared-texture"))]
    pub fn present_probe_size(&mut self, view: u32, w: u32, h: u32) -> Result<u64, String> {
        let found = self
            .shared
            .iter()
            .position(|(v, sh)| *v == view && sh.width == w && sh.height == h);
        match found {
            Some(i) => {
                let sh = self.shared.remove(i);
                self.shared.push(sh);
            }
            None => {
                let made = lumit_gpu::shared::SharedTexture::new(&self.gpu, w, h)?;
                self.shared.push((view, made));
                self.trim_shared_pool();
            }
        }
        self.shared
            .last()
            .map(|(_, sh)| sh.handle())
            .ok_or_else(|| "shared target missing after acquire".to_string())
    }

    #[cfg(all(windows, feature = "shared-texture"))]
    #[must_use]
    pub fn shared_target_count(&self) -> usize {
        self.shared.len()
    }

    #[cfg(all(windows, feature = "shared-texture"))]
    #[must_use]
    pub fn shared_targets(&self) -> Vec<(u32, u32, u32)> {
        self.shared
            .iter()
            .map(|(v, sh)| (*v, sh.width, sh.height))
            .collect()
    }

    /// Let go of whatever [`shared_pool_evictions`] says may go.
    ///
    /// One method for all three platforms' pools because only one of them is
    /// compiled into any given build, and the rule they apply is the same one.
    #[cfg(any(
        all(windows, feature = "shared-texture"),
        all(target_os = "linux", feature = "shared-texture-linux"),
        all(target_os = "macos", feature = "shared-texture-macos")
    ))]
    pub(super) fn trim_shared_pool(&mut self) {
        #[cfg(all(windows, feature = "shared-texture"))]
        {
            let entries: Vec<(u32, u32, u32)> = self
                .shared
                .iter()
                .map(|(v, sh)| (*v, sh.width, sh.height))
                .collect();
            for i in shared_pool_evictions(&entries).into_iter().rev() {
                self.shared.remove(i);
            }
        }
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
            all(windows, feature = "shared-texture"),
            all(target_os = "linux", feature = "shared-texture-linux"),
            all(target_os = "macos", feature = "shared-texture-macos")
        )),
        allow(unused_variables)
    )]
    pub fn drop_view_targets(&mut self, view: u32) {
        #[cfg(all(windows, feature = "shared-texture"))]
        self.shared.retain(|(v, _)| *v != view);
        #[cfg(all(target_os = "linux", feature = "shared-texture-linux"))]
        self.shared_dmabuf.retain(|(v, _)| *v != view);
        #[cfg(all(target_os = "macos", feature = "shared-texture-macos"))]
        self.shared_iosurface.retain(|(v, _)| *v != view);
    }
}
