use crate::GpuContext;

const STIR: u32 = 64;
const FINE: u32 = 96;

fn made(ctx: &GpuContext, entry: &str, binding: u32, side: u32) -> wgpu::TextureView {
    use wgpu::TextureUsages as U;
    let device = &ctx.device;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(entry),
        size: wgpu::Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: side,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format: wgpu::TextureFormat::Rgba8Snorm,
        usage: U::TEXTURE_BINDING | U::STORAGE_BINDING,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(entry),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::StorageTexture {
                access: wgpu::StorageTextureAccess::WriteOnly,
                format: wgpu::TextureFormat::Rgba8Snorm,
                view_dimension: wgpu::TextureViewDimension::D3,
            },
            count: None,
        }],
    });
    let module = device.create_shader_module(wgpu::include_wgsl!("../../fx_smoke_noise.wgsl"));
    let pipeline_layout = ctx.effect_layout(entry, &[&layout]);
    let pipeline = ctx.compute_pipeline(entry, Some(&pipeline_layout), &module, entry);
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(entry),
        layout: &layout,
        entries: &[wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(&view),
        }],
    });
    let mut enc = ctx.encoder(entry);
    let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
        label: Some(entry),
        timestamp_writes: None,
    });
    pass.set_pipeline(&pipeline);
    pass.set_bind_group(0, &group, &[]);
    let groups = side.div_ceil(4);
    pass.dispatch_workgroups(groups, groups, groups);
    drop(pass);
    view
}

pub(super) fn stir(ctx: &GpuContext) -> wgpu::TextureView {
    made(ctx, "gen_stir", 0, STIR)
}

pub(in crate::fx) fn fine(ctx: &GpuContext) -> wgpu::TextureView {
    made(ctx, "gen_fine", 1, FINE)
}
