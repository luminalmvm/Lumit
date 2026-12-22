use super::*;

impl Compositor {
    pub(super) fn accum_copy(&self, ctx: &GpuContext) -> std::sync::Arc<wgpu::RenderPipeline> {
        let build = || {
            std::sync::Arc::new(Self::accum_copy_pipeline(
                ctx,
                &self.shader,
                &self.accum_pipeline_layout,
            ))
        };
        match self.pipeline_accum_copy.lock() {
            Ok(mut copies) => {
                std::sync::Arc::clone(copies.entry(ctx.working()).or_insert_with(build))
            }
            Err(_) => build(),
        }
    }

    pub(super) fn accum_copy_pipeline(
        ctx: &GpuContext,
        shader: &wgpu::ShaderModule,
        layout: &wgpu::PipelineLayout,
    ) -> wgpu::RenderPipeline {
        ctx.device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("composite-accum-copy"),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: shader,
                    entry_point: Some("vs_layer"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: shader,
                    entry_point: Some("fs_copy_f32"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: ctx.working(),
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview: None,
                cache: None,
            })
    }
}
