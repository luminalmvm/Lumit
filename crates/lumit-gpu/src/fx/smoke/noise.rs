use crate::own_shader::OwnShaders as _;
use crate::{GpuContext};

const STIR: u32 = 64;
const FINE: u32 = 96;
const FINE_LEVELS: u32 = 5;

fn made(ctx: &GpuContext, entry: &str, binding: u32, side: u32, levels: u32) -> wgpu::TextureView {
    use wgpu::TextureUsages as U;
    use wgpu::TextureViewDimension::D3;
    let device = &ctx.device;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(entry),
        size: wgpu::Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: side,
        },
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format: wgpu::TextureFormat::Rgba8Snorm,
        usage: U::TEXTURE_BINDING | U::STORAGE_BINDING,
        view_formats: &[],
    });
    let module = device.own_shader(wgpu::include_wgsl!("../../fx_smoke_noise.wgsl"));
    let written = wgpu::BindingType::StorageTexture {
        access: wgpu::StorageTextureAccess::WriteOnly,
        format: wgpu::TextureFormat::Rgba8Snorm,
        view_dimension: D3,
    };
    let read = wgpu::BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Float { filterable: true },
        view_dimension: D3,
        multisampled: false,
    };
    let views: Vec<_> = (0..levels)
        .map(|level| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                base_mip_level: level,
                mip_level_count: Some(1),
                ..Default::default()
            })
        })
        .collect();
    let part = |entry: &str, bound: &[(u32, wgpu::BindingType)]| {
        let entries: Vec<_> = bound
            .iter()
            .map(|&(binding, ty)| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty,
                count: None,
            })
            .collect();
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(entry),
            entries: &entries,
        });
        let pipeline_layout = ctx.effect_layout(entry, &[&layout]);
        let pipeline = ctx.compute_pipeline(entry, Some(&pipeline_layout), &module, entry);
        (layout, pipeline)
    };
    let group = |layout: &wgpu::BindGroupLayout, bound: &[(u32, &wgpu::TextureView)]| {
        let entries: Vec<_> = bound
            .iter()
            .map(|&(binding, view)| wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::TextureView(view),
            })
            .collect();
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(entry),
            layout,
            entries: &entries,
        })
    };
    let (layout, first) = part(entry, &[(binding, written)]);
    let mut passes: Vec<_> = views
        .first()
        .map(|view| (first, group(&layout, &[(binding, view)])))
        .into_iter()
        .collect();
    if levels > 1 {
        let (layout, less) = part("gen_less", &[(1, written), (2, read)]);
        passes.extend(
            views
                .windows(2)
                .map(|two| (less.clone(), group(&layout, &[(2, &two[0]), (1, &two[1])]))),
        );
    }
    let mut enc = ctx.encoder(entry);
    let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
        label: Some(entry),
        timestamp_writes: None,
    });
    for (level, (pipeline, bind)) in passes.iter().enumerate() {
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, bind, &[]);
        let groups = (side >> level).div_ceil(4);
        pass.dispatch_workgroups(groups, groups, groups);
    }
    drop(pass);
    texture.create_view(&Default::default())
}

pub(super) fn stir(ctx: &GpuContext) -> wgpu::TextureView {
    made(ctx, "gen_stir", 0, STIR, 1)
}

pub(in crate::fx) fn fine(ctx: &GpuContext) -> wgpu::TextureView {
    made(ctx, "gen_fine", 1, FINE, FINE_LEVELS)
}
