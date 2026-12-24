#![allow(unsafe_code)]

use wgpu::hal::{api::Metal, Device as _, MemoryFlags, TextureDescriptor, TextureUses};

pub(crate) fn texture(
    device: &wgpu::Device,
    desc: &wgpu::TextureDescriptor,
) -> Option<wgpu::Texture> {
    if desc.usage != crate::WORK_USAGE {
        return None;
    }
    let usage = TextureUses::COPY_SRC
        | TextureUses::COPY_DST
        | TextureUses::RESOURCE
        | TextureUses::STORAGE_WRITE_ONLY
        | TextureUses::COLOR_TARGET;
    unsafe {
        let raw = device.as_hal::<Metal, _, _>(|device| {
            device?
                .create_texture(&TextureDescriptor {
                    label: desc.label,
                    size: desc.size,
                    mip_level_count: desc.mip_level_count,
                    sample_count: desc.sample_count,
                    dimension: desc.dimension,
                    format: desc.format,
                    usage,
                    memory_flags: MemoryFlags::empty(),
                    view_formats: vec![],
                })
                .ok()
        })?;
        Some(device.create_texture_from_hal::<Metal>(raw, desc))
    }
}
