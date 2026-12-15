use crate::{texture_bytes, GpuContext, WORK_USAGE};
use lumit_budget::{Reservation, Tier};
use std::collections::VecDeque;
use std::sync::Mutex;

#[derive(Default)]
pub(super) struct ScratchTextures {
    kept: Mutex<VecDeque<StoredTexture>>,
}

pub(crate) struct StoredTexture {
    pub(crate) texture: wgpu::Texture,
    pub(crate) reservation: Reservation,
}

impl ScratchTextures {
    pub(super) fn available(&self) -> u64 {
        self.kept
            .lock()
            .map_or(0, |kept| kept.iter().map(|t| t.reservation.bytes()).sum())
    }

    pub(super) fn clear(&self) {
        let held = self
            .kept
            .lock()
            .ok()
            .map(|mut held| std::mem::take(&mut *held));
        drop(held);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn contains(&self, matches: impl Fn(&wgpu::Texture) -> bool) -> bool {
        self.kept
            .lock()
            .is_ok_and(|kept| kept.iter().any(|entry| matches(&entry.texture)))
    }

    pub(crate) fn take(&self, matches: impl Fn(&wgpu::Texture) -> bool) -> Option<StoredTexture> {
        let mut held = self.kept.lock().ok()?;
        let index = held.iter().position(|entry| matches(&entry.texture))?;
        held.remove(index)
    }

    pub(crate) fn store(&self, incoming: impl IntoIterator<Item = StoredTexture>, allowance: u64) {
        let Ok(mut kept) = self.kept.lock() else {
            return;
        };
        for entry in incoming {
            kept.push_front(entry);
        }
        let mut used = kept.iter().map(|t| t.reservation.bytes()).sum::<u64>();
        let mut expired = Vec::new();
        while used > allowance {
            let Some(entry) = kept.pop_back() else { break };
            used -= entry.reservation.bytes();
            expired.push(entry);
        }
        drop(kept);
        drop(expired);
    }
}

impl GpuContext {
    pub(crate) fn scratch_allowance(&self) -> u64 {
        let budget = self.ledger().budget(Tier::Vram);
        budget / 8 + budget / 32
    }

    pub fn recycle(&self, tex: wgpu::Texture) {
        if self.frame_depth.get() == 0
            || tex.usage() != WORK_USAGE
            || tex.dimension() != wgpu::TextureDimension::D2
            || tex.sample_count() != 1
            || tex.mip_level_count() != 1
            || tex.depth_or_array_layers() != 1
        {
            return;
        }
        self.pool.borrow_mut().push(tex);
    }

    pub(super) fn cleared_work_texture(&self, w: u32, h: u32) -> Option<wgpu::Texture> {
        if self.frame.try_borrow().is_err() {
            return None;
        }
        let tex = self.recycled_texture(w, h)?;
        let view = tex.create_view(&Default::default());
        let mut enc = self.encoder("work-texture-clear");
        let _ = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("work-texture-clear"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        Some(tex)
    }

    pub(super) fn recycled_texture(&self, w: u32, h: u32) -> Option<wgpu::Texture> {
        let format = self.working();
        let mut pool = self.pool.borrow_mut();
        let found = pool
            .iter()
            .position(|t| t.width() == w && t.height() == h && t.format() == format)
            .map(|index| pool.swap_remove(index));
        drop(pool);
        if found.is_some() || self.frame_depth.get() == 0 {
            return found;
        }
        let StoredTexture {
            texture,
            reservation,
        } = self.scratch.take(|t| {
            t.usage() == WORK_USAGE && t.width() == w && t.height() == h && t.format() == format
        })?;
        self.hold_vram(reservation);
        Some(texture)
    }

    pub(super) fn keep_work_textures(&self) {
        if self.pool.borrow().is_empty() || self.vram_overdrawn() != 0 {
            return;
        }
        let mut charge = self.frame_charge.borrow_mut();
        let Some(charge) = charge.as_mut() else {
            return;
        };
        let allowance = self.scratch_allowance();
        let pool = self.pool.take();
        let mut incoming = Vec::new();
        let mut used = 0;
        for texture in pool.into_iter().rev() {
            let bytes = texture_bytes(texture.format(), texture.width(), texture.height());
            if bytes > allowance - used {
                continue;
            }
            let Some(reservation) = charge.split_off(bytes) else {
                break;
            };
            incoming.push(StoredTexture {
                texture,
                reservation,
            });
            used += bytes;
        }
        self.scratch.store(incoming.into_iter().rev(), allowance);
    }
}
