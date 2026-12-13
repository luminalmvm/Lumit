use super::*;
use crate::profile::viewer::Transfer;

impl HeadlessRenderer {
    pub fn disk_io(&self) -> crate::diskio::DiskIo {
        crate::diskio::spawn(Arc::clone(self.gpu.ledger()))
    }

    pub(super) fn start_demotions(&mut self) {
        for ((key, bgra), evicted, cost_ms) in self.frame_textures.take_evicted() {
            let read_back = !evicted.from_lower_tier
                && self.demotions.len() < MAX_DEMOTIONS_IN_FLIGHT
                && self.parts.is_some();
            if read_back {
                if let Some(parts) = self.parts.as_ref() {
                    self.demotions.push(Demotion {
                        transfer: Transfer::start(),
                        key,
                        bgra,
                        cost_ms,
                        provenance: evicted.provenance,
                        pending: parts
                            .colour
                            .start_readback8(&self.gpu, &self.transfer_source(&evicted.texture)),
                        backup: false,
                    });
                }
            } else {
                self.demotions_dropped += 1;
            }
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

    pub fn start_backup(&mut self, parked: &dyn Fn(u128) -> bool) -> bool {
        if self.demotions.len() >= MAX_DEMOTIONS_IN_FLIGHT {
            return false;
        }
        let Some(parts) = self.parts.as_ref() else {
            return false;
        };
        let Some((key, bgra, held)) = self.frame_textures.keys().find_map(|&(key, bgra)| {
            let held = self.frame_textures.peek(&(key, bgra))?;
            (!held.from_lower_tier && !parked(key) && !self.demotions.iter().any(|d| d.key == key))
                .then_some((key, bgra, held))
        }) else {
            return false;
        };
        self.demotions.push(Demotion {
            transfer: Transfer::start(),
            key,
            bgra,
            cost_ms: held.cost_ms,
            provenance: held.provenance,
            pending: parts
                .colour
                .start_readback8(&self.gpu, &self.transfer_source(&held.texture)),
            backup: true,
        });
        true
    }

    fn take_pooled(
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

    pub fn poll_demotions(&mut self) -> Vec<DemotedFrame> {
        let mut done = Vec::new();
        let mut still_running = Vec::with_capacity(self.demotions.len());
        for mut demotion in std::mem::take(&mut self.demotions) {
            let (width, height) = demotion.pending.size();
            let poll = Transfer::start();
            match demotion.pending.poll(&self.gpu) {
                None => still_running.push(demotion),
                Some(Ok(rgba)) => {
                    let reason = if demotion.backup {
                        "cache_backup"
                    } else {
                        "cache_evict"
                    };
                    let frame = demotion.provenance.frame;
                    poll.record("cache_copy", 0, frame);
                    demotion.transfer.record(reason, rgba.len() as u64, frame);
                    if demotion.backup {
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
                        rgba,
                        bgra: demotion.bgra,
                        cost_ms: demotion.cost_ms,
                        provenance: demotion.provenance,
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

    pub fn upload_frame_texture(&mut self, frame: Promotion<'_>) -> Option<PreparedFrame> {
        let upload = Transfer::start();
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
            _ => std::sync::Arc::new(parts.colour.upload_display8(
                &self.gpu,
                frame.bytes,
                frame.width,
                frame.height,
                frame.bgra,
            )?),
        };
        self.gpu.submit([]);
        upload.record(
            "upload_ram",
            frame.bytes.len() as u64,
            frame.provenance.frame,
        );
        self.frame_textures.insert_with_cost(
            (frame.key, frame.bgra),
            FrameTexture {
                texture: texture.clone(),
                provenance: frame.provenance,
                from_lower_tier: true,
                cost_ms: frame.cost_ms.max(1),
            },
            frame.cost_ms.max(1),
        );
        self.frame_texture_version += 1;
        self.start_demotions();
        Some(PreparedFrame {
            texture,
            reach: self.reach_by_frame.get(&frame.key).copied(),
            cut: self.cut_frames.contains(&frame.key),
        })
    }
}
