use lumit_gpu::pipeline_cache::DevicePipelines as _;
use lumit_gpu::GpuContext;
use wgpu::util::DeviceExt;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const ENCODED: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEEP: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

#[repr(u32)]
#[derive(Clone, Copy)]
pub(super) enum Mode {
    Blend,
    Dissolve,
    Fade,
}

pub(super) struct Mix {
    plain: wgpu::RenderPipeline,
    deep: wgpu::RenderPipeline,
}

impl Mix {
    pub(super) fn new(ctx: &GpuContext) -> Self {
        let shader = ctx
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("video frame mix"),
                source: wgpu::ShaderSource::Wgsl(include_str!("mix.wgsl").into()),
            });
        let pipeline = |format, entry| {
            ctx.device
                .cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("video frame mix"),
                    layout: None,
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some("vertex"),
                        compilation_options: Default::default(),
                        buffers: &[],
                    },
                    primitive: Default::default(),
                    depth_stencil: None,
                    multisample: Default::default(),
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some(entry),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format,
                            blend: None,
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                    }),
                    multiview: None,
                    cache: None,
                })
        };
        Self {
            plain: pipeline(FORMAT, "fragment"),
            deep: pipeline(DEEP, "fragment_codes"),
        }
    }

    pub(super) fn frame(
        &self,
        ctx: &GpuContext,
        a: &wgpu::Texture,
        b: &wgpu::Texture,
        weight: f32,
        mode: Mode,
    ) -> wgpu::Texture {
        let size = match mode {
            Mode::Dissolve => b.size(),
            _ => a.size(),
        };
        let deep = a.format() == DEEP || b.format() == DEEP;
        let (format, views): (_, &[_]) = if deep {
            (DEEP, &[])
        } else {
            (FORMAT, &[ENCODED])
        };
        let mix = if deep { &self.deep } else { &self.plain };
        let output = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("mixed video frame"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: views,
        });
        let encoded = |texture: &wgpu::Texture| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                format: (texture.format() == FORMAT).then_some(ENCODED),
                ..Default::default()
            })
        };
        let mut params = [0; 32];
        params[..4].copy_from_slice(&weight.clamp(0.0, 1.0).to_ne_bytes());
        params[4..8].copy_from_slice(&(mode as u32).to_ne_bytes());
        let (w, h, x, y) =
            lumit_core::pixels::fit_contain(a.width(), a.height(), size.width, size.height);
        for (out, value) in params[16..].chunks_exact_mut(4).zip([w, h, x, y]) {
            out.copy_from_slice(&value.to_ne_bytes());
        }
        let uniform = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("video frame mix parameters"),
                contents: &params,
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("video frame mix inputs"),
            layout: &mix.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&encoded(a)),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&encoded(b)),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: uniform.as_entire_binding(),
                },
            ],
        });
        let mut encoder = ctx.encoder("video frame mix");
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("video frame mix"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &output.create_view(&wgpu::TextureViewDescriptor::default()),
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
            pass.set_pipeline(mix);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        }
        output
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumit_core::pixels::{dissolve_rgba, letterbox_resize, Resample};

    #[test]
    fn a_mixed_size_dissolve_matches_the_cpu_fit() -> Result<(), Box<dyn std::error::Error>> {
        let Some(ctx) = lumit_gpu::test_support::lease() else {
            lumit_gpu::no_adapter();
            return Ok(());
        };
        let colour = lumit_gpu::ColourEngine::new(&ctx);
        let mix = Mix::new(&ctx);
        let pixels = |w, h| {
            (0..w * h)
                .flat_map(|i| {
                    [
                        (i * 11) as u8,
                        (i * 53) as u8,
                        (i * 97) as u8,
                        (i * 31) as u8,
                    ]
                })
                .collect::<Vec<_>>()
        };
        for (aw, ah, bw, bh) in [(31, 23, 69, 32), (98, 50, 37, 61), (32, 32, 33, 32)] {
            let a = pixels(aw, ah);
            let mut b = pixels(bw, bh);
            let first = colour.upload_srgb8(&ctx, &a, aw, ah);
            let next = colour.upload_srgb8(&ctx, &b, bw, bh);
            let result = mix.frame(&ctx, &first, &next, 0.4, Mode::Dissolve);
            let display = colour.snapshot_display(&ctx, &result);
            let actual = colour.readback8(&ctx, &display)?;
            let fitted = letterbox_resize(&a, aw, ah, bw, bh, Resample::Fast);
            dissolve_rgba(&mut b, Some(&fitted), f64::from(0.4f32));
            assert_eq!(actual.len(), b.len());
            let error = actual.iter().zip(b).map(|(a, b)| a.abs_diff(b)).max();
            assert!(error.is_some_and(|e| e <= 2), "dissolve error {error:?}");
        }
        Ok(())
    }

    #[test]
    fn a_deep_mix_keeps_steps_finer_than_eight_bits() -> Result<(), Box<dyn std::error::Error>> {
        let Some(ctx) = lumit_gpu::test_support::lease() else {
            lumit_gpu::no_adapter();
            return Ok(());
        };
        let colour = lumit_gpu::ColourEngine::new(&ctx);
        let mix = Mix::new(&ctx);
        let light = |v: f32| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        let code = |from: u16, i: u32| (f32::from(from) + i as f32) / 1023.0;
        let ramp = |from: u16| {
            let data: Vec<u8> = (0..64)
                .flat_map(|i| [code(from, i), code(from, i), code(from, i), 1.0])
                .flat_map(|v| half::f16::from_f32(v).to_le_bytes())
                .collect();
            let size = wgpu::Extent3d {
                width: 64,
                height: 1,
                depth_or_array_layers: 1,
            };
            let texture = ctx.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("deep video frame"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: DEEP,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            ctx.queue.write_texture(
                texture.as_image_copy(),
                &data,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(64 * 8),
                    rows_per_image: None,
                },
                size,
            );
            texture
        };
        let (first, second) = (ramp(400), ramp(600));
        for (mode, expected) in [
            (
                Mode::Blend,
                (|a, b, light| light((a + b) / 2.0)) as fn(f32, f32, &dyn Fn(f32) -> f32) -> f32,
            ),
            (Mode::Dissolve, |a, b, light| (light(a) + light(b)) / 2.0),
        ] {
            let mixed = mix.frame(&ctx, &first, &second, 0.5, mode);
            assert_eq!(mixed.format(), DEEP);
            let read =
                colour.readback_linear_f32(&ctx, &colour.linearise_video(&ctx, &mixed, None))?;
            for (i, px) in (0..).zip(read.chunks_exact(4)) {
                let want = expected(code(400, i), code(600, i), &light);
                assert!(
                    (px[0] - want).abs() < 1.0 / 1023.0,
                    "{i}: {} not {want}",
                    px[0]
                );
                assert!((px[3] - 1.0).abs() < 1e-3);
            }
            assert!(read
                .chunks_exact(4)
                .zip(read.chunks_exact(4).skip(1))
                .all(|(a, b)| b[0] > a[0]));
        }
        Ok(())
    }
}
