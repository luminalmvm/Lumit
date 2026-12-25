use super::*;

impl HeadlessRenderer {
    /// Render composition `comp_id` at integer `frame` to tightly-packed RGBA8,
    /// returning `(pixels, width, height)`. `scale` of 1.0 is the comp's own
    /// resolution; a smaller positive `scale` downsamples the output.
    ///
    /// Since the comp-walk unification this IS [`Self::render_preview`]
    /// at full decode quality — export and interactive rendering are one path
    /// by construction. The name survives for the callers and tests that mean
    /// "the frame as an export would write it".
    pub fn render_rgba(
        &mut self,
        doc: &Arc<Document>,
        comp_id: Uuid,
        frame: u64,
        scale: f32,
    ) -> Result<(Vec<u8>, u32, u32), String> {
        self.render_preview(doc, comp_id, frame, Quality::default(), scale)
    }

    /// Composite and display-encode one frame WITHOUT showing it — the render
    /// half of [`Self::render_to_shared`], split out so the playback scheduler
    /// can render ahead of the clock into its ring and present each frame only
    /// when it is due (docs/impl/playback-scheduler.md §5). `bgra` chooses the
    /// channel order the eventual present needs (true on the Windows
    /// shared-texture path — ANGLE only opens BGRA surfaces). Shares the
    /// interactive path, so it shares the drag fast path too.
    ///
    /// `cacheable` opts the frame into the VRAM final-frame cache: a held
    /// frame is served without compositing anything, and a rendered one is
    /// kept for next time. Pass false for any render of a document the store
    /// has not committed (a live drag's provisional values) — those pixels
    /// must neither be served stale nor poison the cache.
    ///
    /// The name a cacheable frame is filed under is its content hash, so a frame
    /// whose footage is not yet probed has no name and is simply rendered live
    /// (see [`Self::frame_key`]) — never filed under a promise it cannot keep.
    pub fn render_prepared(
        &mut self,
        doc: &Arc<Document>,
        comp_id: Uuid,
        frame: u64,
        quality: Quality,
        bgra: bool,
        cacheable: bool,
    ) -> Result<PreparedFrame, String> {
        let name = cacheable
            .then(|| self.frame_key(doc, comp_id, frame, quality))
            .flatten();
        self.render_prepared_named(doc, comp_id, frame, quality, bgra, name)
    }

    /// [`Self::render_prepared`] with the frame's content name already computed.
    ///
    /// A caller that has looked in the tiers below before deciding to composite
    /// has necessarily named the frame already, and naming one means hashing the
    /// whole composition at that time — cheap beside a composite, but not free,
    /// and not worth paying twice per frame. `None` means "do not cache this
    /// one", which is both what a provisional drag render wants and what an
    /// unnameable frame (footage still being probed) gets.
    pub fn render_prepared_named(
        &mut self,
        doc: &Arc<Document>,
        comp_id: Uuid,
        frame: u64,
        quality: Quality,
        bgra: bool,
        name: Option<u128>,
    ) -> Result<PreparedFrame, String> {
        let key = name.map(|k| (k, bgra));
        // A held frame is served whether or not this frame is being measured.
        // A cache hit has nothing to say about what the layers cost,
        // but refusing it meant a frame the bar showed green was composited
        // again on arrival. The owner of the
        // tiers measures such a frame afterwards, in an idle moment, rather
        // than making the user wait for the numbers.
        if let Some(held) = key.and_then(|key| self.prepared_from_cache(key)) {
            return Ok(held);
        }
        let started = web_time::Instant::now();
        // A flare that fell back to the previous lens during this composite
        // made a picture of a lens its name does not describe. The
        // name was taken before the render, so it has to be dropped
        // afterwards — the alternative is an entry that lies about its own
        // content, which no later edit or undo can clear. Counted, so
        // only the frames it actually happened to are dropped.
        let subs_before = self.flare_substitutions();
        let cuts_before = lumit_core::largest_picture::cuts();
        let starved_before = self.gpu.starved();
        let (texture, _, _) = self.preview_display_texture_fmt(
            doc,
            comp_id,
            frame,
            quality,
            if bgra { Present::Bgra8 } else { Present::Rgba8 },
        )?;
        let starved = self.gpu.starved() != starved_before || self.gpu.device_lost();
        if let Some(parts) = self.parts.as_ref().filter(|_| starved) {
            parts.fx_cache.borrow_mut().clear();
        }
        let key = key.filter(|_| !starved && self.flare_substitutions() == subs_before);
        let texture = std::sync::Arc::new(texture);
        let handed = self.gpu.hand_over();
        let reach = self.reach_seen;
        let cut = lumit_core::largest_picture::cuts() != cuts_before;
        if let Some(key) = key.filter(|_| cut) {
            self.cut_frames.insert(key.0);
        }
        if let (Some(key), Some(reach)) = (key, reach) {
            self.reach_by_frame.insert(key.0, reach);
        }
        if let Some(key) = key {
            // What it actually cost, so the store's cost-aware eviction has
            // something true to weigh (docs §5.3: stale × cheap × large) and the
            // demotion below can tell a dear frame from a trivial one. Rounded up
            // to at least 1: a cost of zero would divide the eviction score by
            // nothing at all.
            let cost_ms = started.elapsed().as_millis().clamp(1, u128::from(u32::MAX)) as u32;
            self.keep_made_texture(
                key,
                FrameTexture {
                    staged: false,
                    texture: texture.clone(),
                    handed: handed.clone(),
                    provenance: FrameProvenance {
                        comp: comp_id,
                        frame,
                        scale_q: preview_scale_q(quality),
                        quality,
                    },
                    from_lower_tier: false,
                    cost_ms,
                },
            );
        }
        Ok(PreparedFrame {
            texture,
            handed,
            reach,
            cut,
        })
    }

    /// A frame with nothing in it, for the Viewer to show while a comp it
    /// has no picture of yet is made. Any size does, as the Viewer stretches
    /// it over the comp.
    pub fn blank_frame(&mut self, width: u32, height: u32, bgra: bool) -> Option<PreparedFrame> {
        let parts = self.parts.as_ref()?;
        let bytes = vec![0u8; width as usize * height as usize * 4];
        let texture = parts
            .colour
            .upload_display8(&self.gpu, &bytes, width, height, bgra)?;
        Some(PreparedFrame {
            texture: std::sync::Arc::new(texture),
            handed: self.gpu.hand_over(),
            reach: None,
            cut: false,
        })
    }

    /// Read a prepared frame's pixels back off the card, in the channel order
    /// it was made in. For the Scopes: a drag's preview is never held under a
    /// name, and this is how a trace reads the picture the Viewer is showing
    /// rather than the document behind it. Waits for the card, as
    /// [`Self::read_back_frame_texture`] does.
    #[must_use]
    pub fn read_back_prepared(&self, prepared: &PreparedFrame) -> Option<(u32, u32, Vec<u8>)> {
        let parts = self.parts.as_ref()?;
        let bytes = parts
            .colour
            .readback8(&self.gpu, &self.transfer_source(&prepared.texture))
            .ok()?;
        Some((prepared.texture.width(), prepared.texture.height(), bytes))
    }

    /// How many times the held set has changed — bumped by every insert, every
    /// clear and every resize.
    ///
    /// For mirrors of the contents (the cache bar). `(used, entries)` is not
    /// enough to notice a change: a cache sitting AT its budget swaps one frame
    /// for another of the same size, so both numbers stay put while every frame
    /// in it is different. The bar then draws yesterday's holdings for as long
    /// as the cache stays full, which reads as "the fill has stopped".
    #[must_use]
    pub fn frame_texture_version(&self) -> u64 {
        self.frame_texture_version
    }

    /// `(used_bytes, budget_bytes, entries)` of the VRAM final-frame cache.
    #[must_use]
    pub fn frame_texture_stats(&self) -> (usize, usize, usize) {
        (
            self.frame_textures.used_bytes(),
            self.frame_textures.budget_bytes(),
            self.frame_textures.len(),
        )
    }

    /// Every held frame's content hash. Channel order is dropped: one platform
    /// only ever uses one.
    ///
    /// For counting and for tests. The cache bar does NOT read this: under
    /// content keying a hash does not say where its frame sits, so the bar is
    /// built by asking [`Self::has_frame_texture`] for each frame's own name (the
    /// worker does it and publishes the strip, docs/06 §5.6).
    #[must_use]
    pub fn frame_texture_keys(&self) -> Vec<u128> {
        self.frame_textures.keys().map(|&(hash, _)| hash).collect()
    }

    /// Whether the frame named `key` is already held, without touching its
    /// eviction recency — what the idle fill and the cache bar ask before
    /// rendering or drawing.
    #[must_use]
    pub fn has_frame_texture(&self, key: u128, bgra: bool) -> bool {
        self.frame_textures.contains_key(&(key, bgra))
    }

    #[must_use]
    pub fn frame_texture_hits(&self) -> u64 {
        self.frame_texture_hits
    }
}
