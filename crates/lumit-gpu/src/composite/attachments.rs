use crate::GpuContext;
use lumit_budget::{Reservation, Tier};
use std::collections::VecDeque;
use std::sync::Mutex;

#[derive(Default)]
pub(crate) struct Attachments(Mutex<VecDeque<Attachment>>);

pub(crate) struct Attachment {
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
    pub(crate) fn available(&self) -> u64 {
        self.0.lock().map_or(0, |kept| {
            kept.iter()
                .filter_map(|a| a.held.as_ref())
                .map(Reservation::bytes)
                .sum()
        })
    }

    pub(crate) fn clear(&self) {
        let released = self
            .0
            .lock()
            .ok()
            .map(|mut kept| std::mem::take(&mut *kept));
        drop(released);
    }

    fn matches(t: &wgpu::Texture, desc: &wgpu::TextureDescriptor<'_>) -> bool {
        t.size() == desc.size
            && t.sample_count() == desc.sample_count
            && t.format() == desc.format
            && t.usage() == desc.usage
    }

    fn bytes(desc: &wgpu::TextureDescriptor<'_>) -> u64 {
        crate::texture_bytes(desc.format, desc.size.width, desc.size.height)
            .saturating_mul(u64::from(desc.sample_count))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn warm(&self, ctx: &GpuContext, desc: &wgpu::TextureDescriptor<'_>) {
        if ctx.vram_pressure().should_trim()
            || self
                .0
                .lock()
                .is_ok_and(|kept| kept.iter().any(|t| Self::matches(t, desc)))
        {
            return;
        }
        let Some(held) = ctx.ledger().try_reserve(Tier::Vram, Self::bytes(desc)) else {
            return;
        };
        let texture = ctx.make_texture(desc);
        self.put(
            ctx,
            Attachment {
                texture,
                held: Some(held),
            },
        );
    }

    pub(crate) fn get(&self, ctx: &GpuContext, desc: &wgpu::TextureDescriptor<'_>) -> Attachment {
        let found = self.0.lock().ok().and_then(|mut kept| {
            let slot = kept.iter().position(|t| Self::matches(t, desc))?;
            kept.remove(slot)
        });
        found.unwrap_or_else(|| {
            let bytes = Self::bytes(desc);
            let held = ctx.take_frame_credit(bytes);
            if held.is_none() {
                ctx.charge_vram(bytes);
            }
            Attachment {
                texture: ctx.make_texture(desc),
                held,
            }
        })
    }

    pub(crate) fn put(&self, ctx: &GpuContext, texture: Attachment) {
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

pub(crate) fn target(
    label: &'static str,
    width: u32,
    height: u32,
    sample_count: u32,
    format: wgpu::TextureFormat,
) -> wgpu::TextureDescriptor<'static> {
    use wgpu::TextureUsages as U;
    let mut usage = U::RENDER_ATTACHMENT;
    if format == wgpu::TextureFormat::Depth32Float {
        usage |= U::TEXTURE_BINDING;
    }
    wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    }
}
