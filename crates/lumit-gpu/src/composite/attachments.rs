use crate::scratch::{ScratchTextures, StoredTexture};
use crate::GpuContext;
use lumit_budget::Reservation;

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

impl ScratchTextures {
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
        if ctx.vram_pressure().should_trim() || self.contains(|t| Self::matches(t, desc)) {
            return;
        }
        let Some(held) = ctx
            .ledger()
            .try_reserve(lumit_budget::Tier::Vram, Self::bytes(desc))
        else {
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
        if let Some(entry) = self.take(|t| Self::matches(t, desc)) {
            return Attachment {
                texture: entry.texture,
                held: Some(entry.reservation),
            };
        }
        let bytes = Self::bytes(desc);
        let held = ctx.take_frame_credit(bytes);
        if held.is_none() {
            ctx.charge_vram(bytes);
        }
        Attachment {
            texture: ctx.make_texture(desc),
            held,
        }
    }

    pub(crate) fn put(&self, ctx: &GpuContext, entry: Attachment) {
        if let Some(reservation) = entry.held {
            let budget = ctx.scratch_allowance().max(reservation.bytes());
            self.store(
                [StoredTexture {
                    texture: entry.texture,
                    reservation,
                }],
                budget,
            );
        }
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
