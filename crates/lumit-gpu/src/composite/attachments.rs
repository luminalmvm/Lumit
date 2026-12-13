use crate::GpuContext;
use lumit_budget::{Reservation, Tier};
use std::collections::VecDeque;
use std::sync::Mutex;

#[derive(Default)]
pub(super) struct Attachments(Mutex<VecDeque<Attachment>>);

pub(super) struct Attachment {
    texture: wgpu::Texture,
    held: Option<Reservation>,
}

impl std::ops::Deref for Attachment {
    type Target = wgpu::Texture;

    fn deref(&self) -> &Self::Target {
        &self.texture
    }
}

impl Attachments {
    pub(super) fn clear(&self) {
        let released = self
            .0
            .lock()
            .ok()
            .map(|mut kept| std::mem::take(&mut *kept));
        drop(released);
    }

    pub(super) fn get(&self, ctx: &GpuContext, desc: &wgpu::TextureDescriptor<'_>) -> Attachment {
        let found = self.0.lock().ok().and_then(|mut kept| {
            let slot = kept.iter().position(|t| {
                t.size() == desc.size
                    && t.sample_count() == desc.sample_count
                    && t.format() == desc.format
                    && t.usage() == desc.usage
            })?;
            kept.remove(slot)
        });
        found.unwrap_or_else(|| {
            let bytes = crate::texture_bytes(desc.format, desc.size.width, desc.size.height)
                .saturating_mul(u64::from(desc.sample_count));
            let held = ctx.ledger().try_reserve(Tier::Vram, bytes);
            if held.is_none() {
                ctx.charge_vram(bytes);
            }
            Attachment {
                texture: ctx.device.create_texture(desc),
                held,
            }
        })
    }

    pub(super) fn put(&self, ctx: &GpuContext, texture: Attachment) {
        if ctx.vram_pressure().should_trim() {
            self.clear();
            return;
        }
        let Some(held) = texture.held.as_ref() else {
            return;
        };
        let budget = (ctx.ledger().budget(Tier::Vram) / 8).max(held.bytes());
        let mut expired = Vec::new();
        if let Ok(mut kept) = self.0.lock() {
            kept.push_front(texture);
            let size = |a: &Attachment| a.held.as_ref().map_or(0, Reservation::bytes);
            let mut used = kept.iter().map(size).sum::<u64>();
            while used > budget {
                let Some(entry) = kept.pop_back() else { break };
                used -= size(&entry);
                expired.push(entry);
            }
        }
        drop(expired);
    }
}
