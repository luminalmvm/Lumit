use crate::{ColourEngine, DisplayParams, GpuContext, OcioArtefact};

impl ColourEngine {
    pub fn upload_srgb16(
        &self,
        ctx: &GpuContext,
        rgba: &[u8],
        width: u32,
        height: u32,
    ) -> wgpu::Texture {
        let exact = ctx
            .device
            .features()
            .contains(wgpu::Features::TEXTURE_FORMAT_16BIT_NORM);
        let halves;
        let (format, data) = if exact {
            (wgpu::TextureFormat::Rgba16Unorm, rgba)
        } else {
            halves = rgba
                .chunks_exact(2)
                .flat_map(|b| {
                    let code = f32::from(u16::from_le_bytes([b[0], b[1]])) / 65535.0;
                    half::f16::from_f32(code).to_le_bytes()
                })
                .collect::<Vec<u8>>();
            (wgpu::TextureFormat::Rgba16Float, halves.as_slice())
        };
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let texture = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("frame-srgb16"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        ctx.queue.write_texture(
            texture.as_image_copy(),
            data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 8),
                rows_per_image: Some(height),
            },
            size,
        );
        texture
    }

    pub fn linearise_codes(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        ocio: Option<&OcioArtefact>,
    ) -> wgpu::Texture {
        if ocio.is_some() {
            return self.linearise_through(ctx, src, ocio);
        }
        let format = ctx.working();
        let pipelines = self.linearise_pipelines(ctx, format);
        self.pass(
            ctx,
            &pipelines.decode,
            src,
            format,
            wgpu::TextureUsages::COPY_SRC,
            "linearise",
            DisplayParams::NEUTRAL,
            None,
        )
    }
}
