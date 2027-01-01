use super::*;
use crate::profile::viewer::Transfer;

pub(super) struct SpareTexture {
    texture: Arc<wgpu::Texture>,
    _charge: lumit_budget::Reservation,
}

impl FrameTexture {
    fn storage_size(width: u32, height: u32) -> usize {
        (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(4)
            .saturating_add(64)
    }
}

impl lumit_cache::ByteSized for FrameTexture {
    fn byte_size(&self) -> usize {
        Self::storage_size(self.texture.width(), self.texture.height())
    }
}

impl HeadlessRenderer {
    #[must_use]
    pub fn frame_texture_bytes(width: u32, height: u32, quality: Quality) -> usize {
        let (w, h) = lumit_gpu::composite::scaled_size(width, height, composite_scale(quality));
        FrameTexture::storage_size(w, h)
    }

    pub fn disk_io(&self) -> crate::diskio::DiskIo {
        let limit = self
            .preview_codec
            .as_ref()
            .map_or(0, |_| preview_codec::buffer_limit(&self.gpu));
        crate::diskio::spawn(Arc::clone(self.gpu.ledger()), limit)
    }

    pub fn clear_frame_textures(&mut self) {
        self.release_preview_buffers();
        self.frame_textures.clear();
        if let Some(parts) = self.parts.as_ref() {
            parts.fx_cache.borrow_mut().clear();
        }
        self.demotions.clear();
        self.spare_readback = None;
        self.upload_pool.clear();
        self.frame_texture_version += 1;
    }

    pub(super) fn release_preview_buffers(&mut self) {
        if let Some(codec) = self.preview_codec.as_mut() {
            codec.release();
        }
    }

    pub fn set_preview_slots(&mut self, slots: Option<usize>) {
        if slots.is_none() {
            self.release_preview_buffers();
        }
        self.preview_slots = slots.map(|n| n.max(1));
        self.trim_preview_window(0);
    }

    pub fn ram_preview(&self) -> bool {
        self.preview_slots.is_some()
    }

    fn trim_preview_window(&mut self, incoming: usize) {
        let Some(slots) = self.preview_slots else {
            return;
        };
        while self.frame_textures.len() + incoming > slots {
            if !self.frame_textures.evict_one_where(|frame| !frame.staged)
                && self.frame_textures.shed(1) == 0
            {
                break;
            }
            self.frame_texture_version += 1;
        }
        self.start_demotions();
    }

    pub fn copying_frame(&self, key: u128, bgra: bool) -> bool {
        self.demotions
            .iter()
            .any(|d| d.key == key && d.bgra == bgra)
    }

    fn copy_to_ram(
        &mut self,
        key: FrameTextureKey,
        frame: &FrameTexture,
        backup: bool,
        shed: bool,
    ) -> bool {
        if frame.from_lower_tier || self.copying_frame(key.0, key.1) {
            return true;
        }
        let room = if self.demotions_saturated() {
            if !shed || self.demotions.len() >= MAX_DEMOTIONS_IN_FLIGHT + SHED_DEMOTIONS {
                return false;
            }
            let row =
                (frame.texture.width() * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
            let Some(room) = self.ledger().try_reserve(
                lumit_budget::Tier::Ram,
                u64::from(row) * u64::from(frame.texture.height()),
            ) else {
                return false;
            };
            Some(room)
        } else {
            None
        };
        let Some(parts) = self.parts.as_ref() else {
            return false;
        };
        let transfer = Transfer::start();
        let texture = self.transfer_source(&frame.texture);
        let packed = self
            .preview_codec
            .as_mut()
            .and_then(|codec| codec.start(&self.gpu, &texture));
        let pending = match packed {
            Some(p) => preview_codec::Source::Packed(p),
            None => preview_codec::Source::Raw(parts.colour.start_readback8_into(
                &self.gpu,
                &texture,
                self.spare_readback.take(),
            )),
        };
        self.demotions.push(Demotion {
            _room: room,
            transfer,
            key: key.0,
            bgra: key.1,
            cost_ms: frame.cost_ms,
            provenance: frame.provenance,
            pending: pending.into(),
            backup,
        });
        true
    }

    pub fn copy_viewer_readbacks_in_background(&mut self) {
        self.demotion_copies.start();
    }

    fn take_evicted(&mut self) -> Vec<(FrameTextureKey, FrameTexture, u32)> {
        let mut evicted = self.frame_textures.take_evicted();
        if evicted.len() > MAX_DEMOTIONS_IN_FLIGHT.saturating_sub(self.demotions.len()) {
            evicted.sort_by_key(|(_, frame, _)| std::cmp::Reverse(frame.cost_ms));
        }
        evicted
    }

    pub(super) fn start_demotions(&mut self) {
        for (key, evicted, _) in self.take_evicted() {
            if !self.copy_to_ram(key, &evicted, false, false) {
                self.demotions_dropped += 1;
            }
            if self.upload_pool.len() >= MAX_POOLED_TEXTURES
                || !evicted
                    .texture
                    .usage()
                    .contains(wgpu::TextureUsages::COPY_DST)
            {
                continue;
            }
            let size =
                FrameTexture::storage_size(evicted.texture.width(), evicted.texture.height());
            if let Some(charge) = self
                .ledger()
                .try_reserve(lumit_budget::Tier::Vram, size as u64)
            {
                self.upload_pool.push(SpareTexture {
                    texture: evicted.texture,
                    _charge: charge,
                });
            }
        }
    }

    pub fn start_backup(&mut self, skip: &dyn Fn(u128, &FrameProvenance) -> bool) -> bool {
        if self.demotions_saturated() {
            return false;
        }
        let found = self.frame_textures.keys().find_map(|&key| {
            let frame = self.frame_textures.peek(&key)?;
            (!frame.from_lower_tier
                && !skip(key.0, &frame.provenance)
                && !self.copying_frame(key.0, key.1))
            .then(|| (key, frame.clone()))
        });
        found.is_some_and(|(key, frame)| self.copy_to_ram(key, &frame, true, false))
    }

    fn take_pooled(
        &mut self,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
    ) -> Option<std::sync::Arc<wgpu::Texture>> {
        let at = self.upload_pool.iter().position(|spare| {
            let t = &spare.texture;
            std::sync::Arc::strong_count(t) == 1
                && t.width() == width
                && t.height() == height
                && t.format() == format
                && t.usage().contains(wgpu::TextureUsages::COPY_DST)
        })?;
        Some(self.upload_pool.swap_remove(at).texture)
    }

    pub fn poll_demotions(&mut self) -> Vec<DemotedFrame> {
        if self.demotions.is_empty() {
            return Vec::new();
        }
        self.gpu.reclaim();
        let ram_preview = self.ram_preview();
        let mut done = Vec::new();
        let mut still_running = Vec::with_capacity(self.demotions.len());
        for mut demotion in std::mem::take(&mut self.demotions) {
            let (width, height) = demotion.pending.size();
            let poll = Transfer::start();
            match demotion.pending.poll(&self.gpu, &self.demotion_copies) {
                None => still_running.push(demotion),
                Some(Ok(bytes)) => {
                    let reason = if demotion.backup {
                        "cache_backup"
                    } else {
                        "cache_evict"
                    };
                    let frame = demotion.provenance.frame;
                    poll.record("cache_copy", 0, frame);
                    demotion.transfer.record(reason, bytes.len() as u64, frame);
                    demotion.pending.recycle(self);
                    if demotion.backup && ram_preview {
                        if let Some(held) =
                            self.frame_textures.peek_mut(&(demotion.key, demotion.bgra))
                        {
                            held.from_lower_tier = true;
                        }
                    }
                    done.push(DemotedFrame {
                        key: demotion.key,
                        width,
                        height,
                        bytes,
                        bgra: demotion.bgra,
                        cost_ms: demotion.cost_ms,
                        provenance: demotion.provenance,
                        still_on_card: demotion.backup
                            && self.has_frame_texture(demotion.key, demotion.bgra),
                    });
                }
                Some(Err(_)) => self.demotions_failed += 1,
            }
        }
        self.demotions = still_running;
        done
    }

    #[must_use]
    pub fn demotions_in_flight(&self) -> usize {
        self.demotions.len()
    }

    #[must_use]
    pub fn demotions_saturated(&self) -> bool {
        self.demotions.len() >= MAX_DEMOTIONS_IN_FLIGHT
    }

    #[must_use]
    pub fn demotions_failed(&self) -> u64 {
        self.demotions_failed
    }

    #[must_use]
    pub fn demotions_dropped(&self) -> u64 {
        self.demotions_dropped
    }

    pub fn set_frame_texture_budget(&mut self, bytes: usize) {
        let shrinking = bytes < self.frame_textures.budget_bytes();
        self.frame_textures.set_budget(bytes);
        if shrinking {
            self.release_preview_buffers();
            self.upload_pool.clear();
            self.spare_readback = None;
            self.shed_evictions();
        }
        self.frame_texture_version += 1;
    }

    pub(super) fn shed_evictions(&mut self) {
        for (key, frame, _) in self.take_evicted() {
            if !self.copy_to_ram(key, &frame, false, true) {
                self.demotions_dropped += 1;
            }
        }
    }

    fn keep_frame_texture(&mut self, key: (u128, bool), frame: FrameTexture) -> bool {
        let cost = if self.ram_preview() {
            self.copy_to_ram(key, &frame, true, false);
            if !self.frame_textures.contains_key(&key) {
                self.trim_preview_window(1);
            }
            1
        } else {
            frame.cost_ms
        };
        let kept = self.frame_textures.insert_with_cost(key, frame, cost);
        if kept {
            self.frame_texture_version += 1;
        }
        self.start_demotions();
        kept
    }

    pub(super) fn keep_made_texture(&mut self, key: (u128, bool), frame: FrameTexture) {
        let ram_preview = self.ram_preview();
        let kept = self.keep_frame_texture(key, frame.clone());
        let dear = frame.cost_ms >= 250 && self.gpu.refuses_frames_over_budget();
        let refused = !kept && self.frame_textures.budget_bytes() > 0;
        if !ram_preview && (kept && dear || refused) {
            let copied = self.copy_to_ram(key, &frame, kept, false);
            self.demotions_dropped += u64::from(refused && !copied);
        }
    }

    pub(super) fn prepared_from_cache(&mut self, key: FrameTextureKey) -> Option<PreparedFrame> {
        self.frame_textures.peek_mut(&key)?.staged = false;
        let held = self.frame_textures.get(&key)?;
        self.frame_texture_hits += 1;
        Some(PreparedFrame {
            texture: held.texture.clone(),
            handed: held.handed.clone(),
            reach: self.reach_by_frame.get(&key.0).copied(),
            cut: self.cut_frames.contains(&key.0),
        })
    }

    pub fn stage_frame_texture(&mut self, frame: Promotion<'_>) -> bool {
        FrameTexture::storage_size(frame.width, frame.height) <= self.frame_textures.budget_bytes()
            && self.upload_preview(frame, true).is_some()
    }

    pub fn upload_frame_texture(&mut self, frame: Promotion<'_>) -> Option<PreparedFrame> {
        self.upload_preview(frame, false)
    }

    fn upload_preview(&mut self, frame: Promotion<'_>, staged: bool) -> Option<PreparedFrame> {
        let upload = Transfer::start();
        let starved = self.gpu.starved();
        let format = lumit_gpu::ColourEngine::display8_format(frame.bgra);
        lumit_cache::preview::Picture::from_bytes(frame.bytes, frame.width, frame.height)?;
        let texture = match self.take_pooled(frame.width, frame.height, format) {
            Some(free) => free,
            None => std::sync::Arc::new(self.gpu.display8_texture(
                frame.width,
                frame.height,
                frame.bgra,
            )?),
        };
        if let Some(body) = lumit_cache::preview::stream(frame.bytes) {
            self.preview_codec
                .as_mut()?
                .decode(&self.gpu, body, &texture)?;
        } else if !self.parts.as_ref()?.colour.write_display8(
            &self.gpu,
            &texture,
            frame.bytes,
            frame.width,
            frame.height,
        ) {
            return None;
        }
        let handed = self.gpu.hand_over();
        if self.gpu.starved() != starved || self.gpu.device_lost() {
            return None;
        }
        upload.record(
            "upload_ram",
            frame.bytes.len() as u64,
            frame.provenance.frame,
        );
        let kept = self.keep_frame_texture(
            (frame.key, frame.bgra),
            FrameTexture {
                staged,
                texture: texture.clone(),
                handed: handed.clone(),
                provenance: frame.provenance,
                from_lower_tier: frame.kept_below,
                cost_ms: frame.cost_ms.max(1),
            },
        );
        if staged && !kept {
            return None;
        }
        Some(PreparedFrame {
            texture,
            handed,
            reach: self.reach_by_frame.get(&frame.key).copied(),
            cut: self.cut_frames.contains(&frame.key),
        })
    }
}
