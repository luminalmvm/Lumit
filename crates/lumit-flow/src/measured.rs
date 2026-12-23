use lumit_gpu::GpuContext;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Sizes {
    w: u32,
    h: u32,
    out_w: u32,
    out_h: u32,
    stride: u32,
    turn: f32,
    pad: [u32; 2],
}

pub(crate) struct Measured {
    layout: wgpu::BindGroupLayout,
    agree: wgpu::ComputePipeline,
    soften: wgpu::ComputePipeline,
    spread: wgpu::ComputePipeline,
}

pub(crate) struct Out {
    pub(crate) size: (u32, u32),
    pub(crate) turned: bool,
}

impl Measured {
    pub(crate) fn new(ctx: &GpuContext) -> Self {
        let dev = &ctx.device;
        let shader = dev.create_shader_module(wgpu::include_wgsl!("measured.wgsl"));
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty,
            count: None,
        };
        let buffer = |ty| wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let storage = |read_only| buffer(wgpu::BufferBindingType::Storage { read_only });
        let layout = dev.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("flow-measured"),
            entries: &[
                entry(0, buffer(wgpu::BufferBindingType::Uniform)),
                entry(1, storage(true)),
                entry(2, storage(true)),
                entry(3, storage(false)),
                entry(4, storage(false)),
                entry(
                    5,
                    wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba32Float,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                ),
            ],
        });
        let pipeline_layout = dev.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("flow-measured"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let make = |entry: &str| {
            dev.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&pipeline_layout),
                module: &shader,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: ctx.pipeline_cache(),
            })
        };
        Measured {
            agree: make("agree"),
            soften: make("soften"),
            spread: make("spread"),
            layout,
        }
    }

    pub(crate) fn record(
        &self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        (w, h): (usize, usize),
        [field, other]: [&wgpu::Buffer; 2],
        out: &Out,
    ) -> wgpu::Texture {
        let n = (w * h) as u64;
        let buffer = |label, size, usage| {
            ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let params = buffer(
            "flow-measured-params",
            std::mem::size_of::<Sizes>() as u64,
            wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        );
        let (out_w, out_h) = out.size;
        let sizes = Sizes {
            w: w as u32,
            h: h as u32,
            out_w,
            out_h,
            stride: (field.size() / (n * 4)) as u32,
            turn: if out.turned { -1.0 } else { 1.0 },
            pad: [0; 2],
        };
        ctx.queue
            .write_buffer(&params, 0, bytemuck::bytes_of(&sizes));
        let raw = buffer("flow-agreement", n * 4, wgpu::BufferUsages::STORAGE);
        let trust = buffer("flow-confidence", n * 4, wgpu::BufferUsages::STORAGE);
        let texture = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("fx-flow-field"),
            size: wgpu::Extent3d {
                width: out_w,
                height: out_h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let entries: Vec<_> = [&params, field, other, &raw, &trust]
            .map(|b| b.as_entire_binding())
            .into_iter()
            .chain([wgpu::BindingResource::TextureView(&view)])
            .zip(0..)
            .map(|(resource, binding)| wgpu::BindGroupEntry { binding, resource })
            .collect();
        let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("flow-measured"),
            layout: &self.layout,
            entries: &entries,
        });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("flow-measured"),
            timestamp_writes: None,
        });
        pass.set_bind_group(0, &bind, &[]);
        let measured = (w as u32, h as u32);
        for (pipeline, (w, h)) in [
            (&self.agree, measured),
            (&self.soften, measured),
            (&self.spread, out.size),
        ] {
            pass.set_pipeline(pipeline);
            pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
        }
        drop(pass);
        texture
    }
}
