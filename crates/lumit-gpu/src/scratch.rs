use crate::{texture_bytes, GpuContext, WORK_USAGE};
use lumit_budget::{Reservation, Tier};
use std::collections::VecDeque;
use std::sync::Mutex;

#[derive(Default)]
pub(super) struct ScratchTextures {
    work: Mutex<VecDeque<StoredTexture>>,
    pub(super) attachments: crate::composite::attachments::Attachments,
}

struct StoredTexture {
    texture: wgpu::Texture,
    reservation: Reservation,
}

impl ScratchTextures {
    pub(super) fn available(&self) -> u64 {
        let work = self.work.lock().map_or(0, |kept| {
            kept.iter().map(|t| t.reservation.bytes()).sum::<u64>()
        });
        work.saturating_add(self.attachments.available())
    }

    pub(super) fn clear(&self) {
        self.attachments.clear();
        let held = self
            .work
            .lock()
            .ok()
            .map(|mut held| std::mem::take(&mut *held));
        drop(held);
    }

    fn take(&self, w: u32, h: u32, format: wgpu::TextureFormat) -> Option<StoredTexture> {
        let mut held = self.work.lock().ok()?;
        let index = held.iter().position(|entry| {
            let t = &entry.texture;
            t.width() == w && t.height() == h && t.format() == format
        })?;
        held.remove(index)
    }
}

impl GpuContext {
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
        } = self.scratch.take(w, h, format)?;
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
        let allowance = self.ledger().budget(Tier::Vram) / 32;
        let pool = self.pool.take();
        let mut incoming = VecDeque::new();
        let mut used = 0;
        for texture in pool.into_iter().rev() {
            let bytes = texture_bytes(texture.format(), texture.width(), texture.height());
            if bytes > allowance - used {
                continue;
            }
            let Some(reservation) = charge.split_off(bytes) else {
                break;
            };
            incoming.push_back(StoredTexture {
                texture,
                reservation,
            });
            used += bytes;
        }
        let mut expired = Vec::new();
        if let Ok(mut held) = self.scratch.work.lock() {
            used += held.iter().map(|x| x.reservation.bytes()).sum::<u64>();
            incoming.append(&mut held);
            std::mem::swap(&mut incoming, &mut held);
            while used > allowance {
                let Some(entry) = held.pop_back() else { break };
                used -= entry.reservation.bytes();
                expired.push(entry);
            }
        }
        drop(expired);
    }
}
