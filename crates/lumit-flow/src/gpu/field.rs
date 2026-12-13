use lumit_gpu::pipeline_cache::DevicePipelines as _;
use super::{FlowError, GpuFlow};
use lumit_gpu::GpuContext;
use wgpu::util::DeviceExt;

pub(super) struct FieldPass {
    agreement: wgpu::ComputePipeline,
    pack: wgpu::ComputePipeline,
}

impl FieldPass {
    pub(super) fn new(ctx: &GpuContext) -> Self {
        let shader = ctx
            .device
            .create_shader_module(wgpu::include_wgsl!("field.wgsl"));
        let pipe = |entry| {
            ctx.device
                .cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(entry),
                    layout: None,
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    cache: None,
                })
        };
        Self {
            agreement: pipe("agreement"),
            pack: pipe("pack"),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn encode(
        &self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        (forward, backward): (&wgpu::Buffer, &wgpu::Buffer),
        (w, h): (u32, u32),
        size: wgpu::Extent3d,
        (turned, tiny): (bool, bool),
    ) -> wgpu::Texture {
        let params = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("flow picture parameters"),
                contents: bytemuck::cast_slice(&[w, h, turned as u32, tiny as u32]),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let raw_bytes = u64::from(w) * u64::from(h) * 4;
        let raw = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("flow agreement"),
            size: raw_bytes,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let output = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("flow vectors and confidence"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = output.create_view(&Default::default());
        let pack = group(
            ctx,
            &self.pack,
            &[
                buffer(0, &params),
                buffer(1, forward),
                buffer(4, &raw),
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
            ],
        );
        if !tiny {
            let agree = group(
                ctx,
                &self.agreement,
                &[
                    buffer(0, &params),
                    buffer(1, forward),
                    buffer(2, backward),
                    buffer(3, &raw),
                ],
            );
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.agreement);
            pass.set_bind_group(0, &agree, &[]);
            pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
        }
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.pack);
            pass.set_bind_group(0, &pack, &[]);
            pass.dispatch_workgroups(size.width.div_ceil(8), size.height.div_ceil(8), 1);
        }
        output
    }
}

fn buffer(binding: u32, resource: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: resource.as_entire_binding(),
    }
}

fn group(
    ctx: &GpuContext,
    pipeline: &wgpu::ComputePipeline,
    entries: &[wgpu::BindGroupEntry<'_>],
) -> wgpu::BindGroup {
    ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("flow picture inputs"),
        layout: &pipeline.get_bind_group_layout(0),
        entries,
    })
}

impl GpuFlow {
    pub(crate) fn field_texture(
        &mut self,
        a: &wgpu::Texture,
        b: &wgpu::Texture,
        set: &crate::FlowSettings,
        turned: bool,
    ) -> Result<wgpu::Texture, FlowError> {
        let (w, h) = self.prepare_textures(a, b, set)?;
        let tiny = w < crate::PATCH || h < crate::PATCH;
        let (mut encoder, pair, size) = if tiny {
            (
                self.ctx.device.create_command_encoder(&Default::default()),
                (&self.dummy_ro, &self.dummy_ro),
                (1, 1),
            )
        } else {
            let (encoder, plan) = self.solve_encoder()?;
            (
                encoder,
                (&plan.levels[0].dense_ab, &plan.levels[0].dense_ba),
                (w as u32, h as u32),
            )
        };
        let output = self.field.encode(
            &self.ctx,
            &mut encoder,
            pair,
            size,
            a.size(),
            (turned, tiny),
        );
        self.ctx.queue.submit([encoder.finish()]);
        Ok(output)
    }
}
