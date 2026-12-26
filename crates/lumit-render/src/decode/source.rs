use std::sync::Arc;

pub(crate) enum DecodedSource {
    Host(Arc<Vec<u8>>),
    #[cfg_attr(
        not(all(feature = "desktop-vulkan", any(windows, target_os = "linux"))),
        allow(dead_code)
    )]
    Gpu {
        texture: wgpu::Texture,
        neighbours: Vec<(i32, wgpu::Texture)>,
        motion: Vec<i32>,
    },
}

impl DecodedSource {
    pub(crate) fn host(&self) -> Option<&Arc<Vec<u8>>> {
        match self {
            Self::Host(bytes) => Some(bytes),
            Self::Gpu { .. } => None,
        }
    }

    pub(crate) fn texture(&self) -> Option<&wgpu::Texture> {
        match self {
            Self::Gpu { texture, .. } => Some(texture),
            Self::Host(_) => None,
        }
    }
}

#[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
impl super::CompLayerPixels {
    pub(crate) fn resident(job: &super::CompJob, texture: wgpu::Texture) -> Self {
        Self {
            layer: job.layer,
            at: job.at,
            elsewhere: Vec::new(),
            width: texture.width(),
            height: texture.height(),
            format: if texture.format() == wgpu::TextureFormat::Rgba16Float {
                lumit_media::decode::PixelFormat::Srgb16
            } else {
                lumit_media::decode::PixelFormat::Srgb8
            },
            source: DecodedSource::Gpu {
                texture,
                neighbours: Vec::new(),
                motion: Vec::new(),
            },
            natural_w: job.natural_w,
            natural_h: job.natural_h,
            temporal: Vec::new(),
            flow_fields: Vec::new(),
            shutter: Vec::new(),
            source_key: job.source_key(),
            source_frame: job.source_frame as i64,
            blend: job.blend.map(|(frame, weight)| (frame as i64, weight)),
        }
    }
}
