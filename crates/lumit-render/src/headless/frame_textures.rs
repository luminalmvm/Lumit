use super::*;

#[cfg(test)]
thread_local! {
    pub(super) static NO_ROOM: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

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
        // again — and fenced at every layer — on arrival. The owner of the
        // tiers measures such a frame afterwards, in an idle moment, rather
        // than making the user wait for the numbers.
        if let Some(key) = key {
            if let Some(held) = self.frame_textures.get(&key) {
                self.frame_texture_hits += 1;
                return Ok(PreparedFrame {
                    texture: held.texture.clone(),
                    handed: held.handed.clone(),
                    reach: self.reach_by_frame.get(&key.0).copied(),
                    cut: self.cut_frames.contains(&key.0),
                });
            }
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
        #[cfg(test)]
        if NO_ROOM.take() {
            self.gpu.starve();
        }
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
            let provenance = FrameProvenance {
                comp: comp_id,
                frame,
                scale_q: preview_scale_q(quality),
                quality,
            };
            let kept = self.frame_textures.insert_with_cost(
                key,
                FrameTexture {
                    texture: texture.clone(),
                    handed: handed.clone(),
                    provenance,
                    from_lower_tier: false,
                    cost_ms,
                },
                cost_ms,
            );
            if kept && cost_ms >= 250 && self.gpu.refuses_frames_over_budget() {
                self.back_up_texture(key.0, bgra);
            } else if !kept && self.frame_texture_stats().1 > 0 {
                self.demote_texture(key.0, bgra, cost_ms, provenance, &texture, false);
            }
            self.frame_texture_version += 1;
            self.start_demotions();
        }
        Ok(PreparedFrame {
            texture,
            handed,
            reach,
            cut,
        })
    }

    /// Start reading back whatever that insert pushed out of VRAM, so it can
    /// fall to the tiers below instead of being lost (docs/06 §5.3's demotion).
    ///
    /// Nothing here waits: each read-back is *encoded* and left running on the
    /// graphics card, which is what keeps an eviction off the preview's critical
    /// path. A frame beyond the in-flight ceiling is dropped, the cheapest
    /// first, unless a shed has memory reserved for it.
    pub(super) fn start_demotions(&mut self) {
        self.demote_evicted(false);
    }

    pub(super) fn demote_evicted(&mut self, shed: bool) {
        let mut evictions = self.frame_textures.take_evicted();
        if evictions.len() > MAX_DEMOTIONS_IN_FLIGHT.saturating_sub(self.demotions.len()) {
            evictions.sort_unstable_by_key(|(_, _, cost)| std::cmp::Reverse(*cost));
        }
        for ((key, bgra), evicted, cost_ms) in evictions {
            // Already downstairs, or no room in flight: both mean this frame is
            // not read back, and neither loses anything but a possible re-render.
            if !evicted.from_lower_tier && !self.demotions.iter().any(|d| d.key == key) {
                self.demote_texture(
                    key,
                    bgra,
                    cost_ms,
                    evicted.provenance,
                    &evicted.texture,
                    shed,
                );
            } else {
                self.demotions_dropped += 1;
            }
            // The texture itself can serve the next promoted frame, whether or
            // not its pixels went downstairs. Only a texture that a promotion
            // made can: a composited frame is a render target, and the card does
            // not let you write bytes into one. A present may still hold the
            // texture; the pool tests for that before it hands one out.
            if self.upload_pool.len() < MAX_POOLED_TEXTURES
                && evicted
                    .texture
                    .usage()
                    .contains(wgpu::TextureUsages::COPY_DST)
            {
                self.upload_pool.push(evicted.texture);
            }
        }
    }

    fn demote_texture(
        &mut self,
        key: u128,
        bgra: bool,
        cost_ms: u32,
        provenance: FrameProvenance,
        texture: &wgpu::Texture,
        shed: bool,
    ) {
        let in_flight = self.demotions.len();
        let room = if in_flight < MAX_DEMOTIONS_IN_FLIGHT {
            Some(None)
        } else if shed && in_flight < MAX_DEMOTIONS_IN_FLIGHT + super::demotions::SHED_DEMOTIONS {
            let row = (texture.width() * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
            self.ledger()
                .try_reserve(
                    lumit_budget::Tier::Ram,
                    u64::from(row) * u64::from(texture.height()),
                )
                .map(Some)
        } else {
            None
        };
        if let (Some(room), Some(parts)) = (room, self.parts.as_ref()) {
            self.demotions.push(Demotion {
                key,
                bgra,
                cost_ms,
                provenance,
                pending: parts.colour.start_packed_readback8(&self.gpu, texture),
                backup: false,
                #[cfg(windows)]
                copying: None,
                room,
            });
            return;
        }
        self.demotions_dropped += 1;
    }

    /// Copy one held frame down to the tiers below **without evicting it** —
    /// the idle backup (docs/06 §5.5).
    ///
    /// # Why this has to exist
    ///
    /// Until now a frame reached the disk tier by exactly one route: it was
    /// pushed out of the card's cache, read back, and parked on the way down.
    /// That route needs the cache to be *full*. Give the card's cache a budget
    /// larger than a session ever fills — 10 GB, say — and it is never full,
    /// nothing is ever pushed out, and thus nothing is ever written to disk. The
    /// tier that exists to make tomorrow's session start warm stayed empty, and
    /// the bigger the budget the user gave it, the more certainly it stayed
    /// empty. That is the wrong way round.
    ///
    /// So the ladder gets a second way down, for when there is time to spare:
    /// pick a held frame that is not on disk yet, and start a read-back of it.
    /// The frame stays on the card and keeps serving the Viewer; what goes down
    /// is a copy.
    ///
    /// `parked` answers "is this frame already on disk?" — the owner's mirror of
    /// the disk tier, asked here so this crate needs no knowledge of where the
    /// frames go.
    ///
    /// Returns whether a copy was started. `false` means there is nothing left
    /// to back up, or no room in flight, which is the caller's signal to stop
    /// asking until something changes.
    pub fn start_backup(&mut self, parked: &dyn Fn(u128) -> bool) -> bool {
        if self.demotions.len() >= MAX_DEMOTIONS_IN_FLIGHT {
            return false;
        }
        // The first held frame that is not downstairs and is not already on its
        // way there. Order does not matter: every held frame is wanted on disk
        // eventually, and the caller comes back for the next one.
        let Some(&(key, bgra)) = self
            .frame_textures
            .keys()
            .find(|(key, _)| !parked(*key) && !self.demotions.iter().any(|d| d.key == *key))
        else {
            return false;
        };
        self.back_up_texture(key, bgra)
    }

    fn back_up_texture(&mut self, key: u128, bgra: bool) -> bool {
        if self.demotions.len() >= MAX_DEMOTIONS_IN_FLIGHT
            || self.demotions.iter().any(|d| d.key == key)
        {
            return false;
        }
        let Some(parts) = self.parts.as_ref() else {
            return false;
        };
        let Some(held) = self.frame_textures.peek(&(key, bgra)) else {
            return false;
        };
        if held.from_lower_tier {
            return false;
        }
        self.demotions.push(Demotion {
            key,
            bgra,
            cost_ms: held.cost_ms,
            provenance: held.provenance,
            pending: parts
                .colour
                .start_packed_readback8(&self.gpu, &held.texture),
            backup: true,
            #[cfg(windows)]
            copying: None,
            room: None,
        });
        true
    }

    /// Take a texture from the pool that the next promoted frame can use, if
    /// there is one.
    ///
    /// A texture is only free when this pool holds the last share of it. A
    /// present holds a share for as long as it can show the frame, and a write
    /// into a texture that is still on screen would show the wrong picture. The
    /// share count is thus the test, and it needs no bookkeeping of its own.
    pub(super) fn take_pooled(
        &mut self,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
    ) -> Option<std::sync::Arc<wgpu::Texture>> {
        let at = self.upload_pool.iter().position(|t| {
            std::sync::Arc::strong_count(t) == 1
                && t.width() == width
                && t.height() == height
                && t.format() == format
                && t.usage().contains(wgpu::TextureUsages::COPY_DST)
        })?;
        Some(self.upload_pool.swap_remove(at))
    }

    #[must_use]
    pub fn demotions_in_flight(&self) -> usize {
        self.demotions.len()
    }

    /// Whether every read-back slot is taken, so the next eviction would be
    /// dropped rather than read back. The fill waits on this rather than
    /// rendering a frame the card would then let go.
    #[must_use]
    pub fn demotions_saturated(&self) -> bool {
        self.demotions.len() >= MAX_DEMOTIONS_IN_FLIGHT
    }

    /// How many demotion read-backs the card has refused so far. Each is a
    /// frame that left VRAM and reached no lower tier, by design (a miss costs
    /// a render); a test counting held frames subtracts these.
    #[must_use]
    pub fn demotions_failed(&self) -> u64 {
        self.demotions_failed
    }

    /// How many evictions never started a read-back — see the field. A test
    /// counting held frames subtracts these as well as the refusals.
    #[must_use]
    pub fn demotions_dropped(&self) -> u64 {
        self.demotions_dropped
    }

    /// Put a frame held as bytes back on the graphics card — the way UP the
    /// ladder (docs/06 §5.1: "promotes RAM→VRAM, and disk→RAM→VRAM ahead of the
    /// playhead").
    ///
    /// **This is the piece that makes the lower tiers worth having.** Until it
    /// existed nothing could turn held bytes into a texture the Viewer shows, so
    /// a frame demoted out of VRAM — or read back off disk — would have been
    /// composited again anyway, and the tiers below were bookkeeping with no
    /// payoff. Now a promoted frame is presented exactly like a freshly rendered
    /// one, and lands in the VRAM cache so the next visit is free too.
    ///
    /// `None` when the payload is not exactly one frame of the stated size — a
    /// corrupt or truncated entry is refused rather than shown as garbage.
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

    pub fn upload_frame_texture(&mut self, frame: Promotion<'_>) -> Option<PreparedFrame> {
        // A texture that the cache has finished with, and that nothing shows any
        // more, holds the next frame as well as a new one does. Playback goes
        // past a promoted frame each time it comes round, so a new texture for
        // each of them is an allocation on the card for each frame.
        let format = lumit_gpu::ColourEngine::display8_format(frame.bgra);
        let pooled = self.take_pooled(frame.width, frame.height, format);
        let parts = self.parts.as_ref()?;
        let texture = match pooled {
            Some(free)
                if parts.colour.write_display8(
                    &self.gpu,
                    &free,
                    frame.bytes,
                    frame.width,
                    frame.height,
                ) =>
            {
                free
            }
            // Nothing free of the correct size, or a payload the write refused:
            // make one, which also refuses a payload that is not one frame.
            _ => std::sync::Arc::new(parts.colour.upload_display8(
                &self.gpu,
                frame.bytes,
                frame.width,
                frame.height,
                frame.bgra,
            )?),
        };
        let handed = self.gpu.hand_over();
        self.frame_textures.insert_with_cost(
            (frame.key, frame.bgra),
            FrameTexture {
                texture: texture.clone(),
                handed: handed.clone(),
                provenance: frame.provenance,
                from_lower_tier: frame.kept_below,
                cost_ms: frame.cost_ms.max(1),
            },
            frame.cost_ms.max(1),
        );
        self.frame_texture_version += 1;
        // An upload can displace something, exactly as a render can; the frame it
        // displaces has the same right to fall downstairs.
        self.start_demotions();
        Some(PreparedFrame {
            texture,
            handed,
            reach: self.reach_by_frame.get(&frame.key).copied(),
            cut: self.cut_frames.contains(&frame.key),
        })
    }

    /// Read a prepared frame's pixels back off the card, in the channel order
    /// it was made in. For the Scopes: a drag's preview is never held under a
    /// name, and this is how a trace reads the picture the Viewer is showing
    /// rather than the document behind it. Waits for the card, as every
    /// read-back here does.
    #[must_use]
    pub fn read_back_prepared(&self, prepared: &PreparedFrame) -> Option<(u32, u32, Vec<u8>)> {
        let parts = self.parts.as_ref()?;
        let bytes = parts.colour.readback8(&self.gpu, &prepared.texture).ok()?;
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

    pub fn set_frame_texture_budget(&mut self, bytes: usize) {
        self.frame_textures.set_budget(bytes);
        self.frame_texture_version += 1;
    }

    pub fn clear_frame_textures(&mut self) {
        self.frame_textures.clear();
        // The per-effect intermediates go with the frames: a user
        // who asked for an empty cache meant all of it.
        if let Some(parts) = self.parts.as_ref() {
            parts.fx_cache.borrow_mut().clear();
        }
        // Give the memory on the card back as well: the pool exists to make
        // promotions cheap, and after a clear there is nothing to promote.
        self.upload_pool.clear();
        self.frame_texture_version += 1;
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
