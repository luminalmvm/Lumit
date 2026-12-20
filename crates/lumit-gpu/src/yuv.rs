use crate::GpuContext;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct YuvMatrix {
    pub grey: i32,
    pub ky: i32,
    pub oy: i32,
    pub rv: i32,
    pub gu: i32,
    pub gv: i32,
    pub bu: i32,
}

pub struct YuvPlanes<'a> {
    pub width: u32,
    pub height: u32,
    pub across: u32,
    pub down: u32,
    pub wide: bool,
    pub planes: [&'a [u8]; 3],
    pub matrix: YuvMatrix,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniform {
    matrix: YuvMatrix,
    across: u32,
    down: u32,
    last: u32,
    wide: u32,
    interleaved: u32,
}

impl YuvPlanes<'_> {
    fn formats(&self) -> (wgpu::TextureFormat, wgpu::TextureFormat, u32) {
        if self.wide {
            (
                wgpu::TextureFormat::R16Uint,
                wgpu::TextureFormat::Rg16Uint,
                2,
            )
        } else {
            (wgpu::TextureFormat::R8Uint, wgpu::TextureFormat::Rg8Uint, 1)
        }
    }

    fn reserve(&self, ctx: &GpuContext) -> Option<lumit_budget::Reservation> {
        let (cw, ch) = self.chroma_size();
        let pixels = u64::from(self.width) * u64::from(self.height);
        let chroma = u64::from(cw) * u64::from(ch);
        let bytes = pixels
            .saturating_add(chroma.saturating_mul(2))
            .saturating_mul(if self.wide { 2 } else { 1 });
        if ctx.in_frame() {
            ctx.charge_vram(bytes);
            None
        } else {
            ctx.pool.reserve(ctx.ledger(), bytes).ok()
        }
    }

    fn chroma_size(&self) -> (u32, u32) {
        (
            self.width.div_ceil(1 << self.across),
            self.height.div_ceil(1 << self.down),
        )
    }
}

pub struct YuvEngine {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    deep: wgpu::RenderPipeline,
}

impl YuvEngine {
    #[must_use]
    pub fn new(ctx: &GpuContext) -> Self {
        let plane = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Uint,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = ctx
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("yuv"),
                entries: &[
                    plane(0),
                    plane(1),
                    plane(2),
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                ],
            });
        let shader = ctx
            .device
            .create_shader_module(wgpu::include_wgsl!("yuv.wgsl"));
        let pipeline_layout = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("yuv"),
                bind_group_layouts: &[&layout],
                push_constant_ranges: &[],
            });
        let make = |format: wgpu::TextureFormat| {
            ctx.device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("yuv"),
                    layout: Some(&pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some("vs"),
                        compilation_options: Default::default(),
                        buffers: &[],
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some("fs"),
                        compilation_options: Default::default(),
                        targets: &[Some(format.into())],
                    }),
                    primitive: wgpu::PrimitiveState::default(),
                    depth_stencil: None,
                    multisample: wgpu::MultisampleState::default(),
                    multiview: None,
                    cache: None,
                })
        };
        let pipeline = make(wgpu::TextureFormat::Rgba8Unorm);
        let deep = make(wgpu::TextureFormat::Rgba16Float);
        Self {
            layout,
            pipeline,
            deep,
        }
    }

    pub fn convert(&self, ctx: &GpuContext, planes: &YuvPlanes<'_>, target: &wgpu::TextureView) {
        let interleaved = planes.planes[2].is_empty();
        let _held = planes.reserve(ctx);
        let (one, two, bytes) = planes.formats();
        let chroma = planes.chroma_size();
        let luma = upload(
            ctx,
            one,
            (planes.width, planes.height),
            bytes,
            planes.planes[0],
        );
        let (format, per) = if interleaved {
            (two, 2 * bytes)
        } else {
            (one, bytes)
        };
        let cb = upload(ctx, format, chroma, per, planes.planes[1]);
        let cr = if interleaved {
            None
        } else {
            Some(upload(ctx, one, chroma, bytes, planes.planes[2]))
        };
        self.draw(
            ctx,
            &mut ctx.encoder("yuv"),
            planes,
            target,
            (&luma, &cb, cr.as_ref()),
        );
    }

    #[cfg(all(windows, feature = "vulkan-video"))]
    #[must_use]
    pub fn convert_video(
        &self,
        ctx: &GpuContext,
        planes: &YuvPlanes<'_>,
        target: &wgpu::TextureView,
        video: &crate::video::VideoFrame,
    ) -> bool {
        if planes.width == 0 || planes.height == 0 || planes.across > 1 || planes.down > 1 {
            return false;
        }
        let _held = planes.reserve(ctx);
        let (one, two, _) = planes.formats();
        let y = plane(ctx, one, (planes.width, planes.height));
        let uv = plane(ctx, two, planes.chroma_size());
        let fresh = ctx.in_frame() && ctx.frame.borrow().is_none();
        let mut encoder = ctx.encoder("yuv");
        if !video.copy_planes(ctx, &mut encoder, &y, &uv) {
            drop(encoder.owned.take());
            if fresh {
                if let Some(slot) = encoder.batched.as_mut() {
                    slot.take();
                }
            }
            return false;
        }
        self.draw(ctx, &mut encoder, planes, target, (&y, &uv, None));
        true
    }

    fn draw(
        &self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        planes: &YuvPlanes<'_>,
        target: &wgpu::TextureView,
        (luma, cb, cr): (&wgpu::Texture, &wgpu::Texture, Option<&wgpu::Texture>),
    ) {
        let uniform = Uniform {
            matrix: planes.matrix,
            across: planes.across,
            down: planes.down,
            last: cb.width().saturating_sub(1),
            wide: u32::from(planes.wide),
            interleaved: u32::from(cr.is_none()),
        };
        let buffer = wgpu::util::DeviceExt::create_buffer_init(
            &ctx.device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("yuv"),
                contents: bytemuck::bytes_of(&uniform),
                usage: wgpu::BufferUsages::UNIFORM,
            },
        );
        let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("yuv"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(
                        &luma.create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(
                        &cb.create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(
                        &cr.unwrap_or(cb).create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: buffer.as_entire_binding(),
                },
            ],
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("yuv"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(if planes.wide {
                &self.deep
            } else {
                &self.pipeline
            });
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}

fn plane(
    ctx: &GpuContext,
    format: wgpu::TextureFormat,
    (width, height): (u32, u32),
) -> wgpu::Texture {
    let size = wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("yuv-plane"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn upload(
    ctx: &GpuContext,
    format: wgpu::TextureFormat,
    (width, height): (u32, u32),
    bytes: u32,
    data: &[u8],
) -> wgpu::Texture {
    let texture = plane(ctx, format, (width, height));
    ctx.queue.write_texture(
        texture.as_image_copy(),
        data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width * bytes),
            rows_per_image: Some(height),
        },
        texture.size(),
    );
    texture
}
