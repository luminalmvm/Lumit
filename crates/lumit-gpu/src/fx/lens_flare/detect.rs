use crate::own_shader::OwnShaders;
use crate::pipeline_cache::DevicePipelines as _;
/// Detection tile side — must equal `lens_flare::DETECT_TILE` (pinned by
/// the same test).
pub(in crate::fx) const DETECT_TILE: u32 = 16;

pub(in crate::fx) const TILE_BYTES: u64 = 128;

pub(super) const SUM_BYTES: u64 =
    super::tables::MAX_SOURCES as u64 * super::tables::SHAPE_CELLS as u64 * 9 * 4;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(in crate::fx) struct DetectParams {
    pub(in crate::fx) w: u32,
    pub(in crate::fx) h: u32,
    pub(in crate::fx) tiles_x: u32,
    pub(in crate::fx) tiles_y: u32,
    pub(in crate::fx) threshold: f32,
    pub(in crate::fx) softness: f32,
    pub(in crate::fx) use_source_colour: u32,
    /// 1 = read the matte inverted (`1 − rgb`), the Matte row's Invert;
    /// mirrors `lumit_core`'s `detect_lights` argument.
    pub(in crate::fx) invert: u32,
    pub(in crate::fx) tint: [f32; 3],
    pub(in crate::fx) max_lights: u32,
    pub(in crate::fx) scale: f32,
    pub(in crate::fx) pad: [u32; 3],
}

pub(in crate::fx) fn depth_pass(
    device: &wgpu::Device,
) -> (wgpu::BindGroupLayout, wgpu::ComputePipeline) {
    let module = device.own_shader(wgpu::ShaderModuleDescriptor {
        label: Some("fx-lens-flare-depth"),
        source: wgpu::ShaderSource::Wgsl(include_str!("../../fx_lens_flare_depth.wgsl").into()),
    });
    let entry = |binding: u32, ty: wgpu::BindingType| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty,
        count: None,
    };
    let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("fx-lens-flare-depth"),
        entries: &[
            entry(
                0,
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
            ),
            entry(
                1,
                wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
            ),
            entry(
                2,
                wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
            ),
        ],
    });
    let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("fx-lens-flare-depth"),
        bind_group_layouts: &[&bgl],
        push_constant_ranges: &[],
    });
    let pipe = device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("fx-lens-flare-depth"),
        layout: Some(&pl),
        module: &module,
        entry_point: Some("flare_depth"),
        compilation_options: Default::default(),
        cache: None,
    });
    (bgl, pipe)
}
