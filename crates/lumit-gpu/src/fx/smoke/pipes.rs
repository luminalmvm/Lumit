use super::{noise, solve};
use crate::own_shader::OwnShaders as _;
use crate::GpuContext;

pub(super) type Kernel = (wgpu::BindGroupLayout, wgpu::ComputePipeline);

pub(in crate::fx) struct SmokePipelines {
    pub(super) step: wgpu::BindGroupLayout,
    pub(super) solve: solve::SolvePipelines,
    pub(super) wipe: Kernel,
    pub(super) solids: Kernel,
    pub(super) source: Kernel,
    pub(super) middle: Kernel,
    pub(super) curl: Kernel,
    pub(super) force: Kernel,
    pub(super) push: Kernel,
    pub(super) spread: Kernel,
    pub(super) settle: Kernel,
    pub(super) carry: Kernel,
    pub(super) sharpen: Kernel,
    pub(super) maps: Kernel,
    pub(super) list: Kernel,
    pub(super) forget: Kernel,
    pub(super) gas_carry: Kernel,
    pub(super) react: Kernel,
    pub(super) embers: Kernel,
    pub(super) splat: Kernel,
    pub(super) stir: wgpu::TextureView,
    pub(super) clamped: wgpu::Sampler,
    pub(super) wrapped: wgpu::Sampler,
}

pub(super) fn buffer_entry(binding: u32, read_only: bool) -> wgpu::BindGroupLayoutEntry {
    entry(
        binding,
        wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
    )
}

fn entry(binding: u32, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty,
        count: None,
    }
}

fn entry_of(binding: u32) -> wgpu::BindGroupLayoutEntry {
    match binding {
        0 | 1 => entry(
            binding,
            wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        ),
        2..=11 => entry(
            binding,
            wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D3,
                multisampled: false,
            },
        ),
        12 | 13 => entry(
            binding,
            wgpu::BindingType::StorageTexture {
                access: wgpu::StorageTextureAccess::WriteOnly,
                format: wgpu::TextureFormat::Rgba16Float,
                view_dimension: wgpu::TextureViewDimension::D3,
            },
        ),
        14..=19 | 22 | 26 => buffer_entry(binding, false),
        _ => buffer_entry(binding, true),
    }
}

const KERNELS: [(&str, &[u32]); 17] = [
    ("wipe", &[12]),
    ("smoke_solids", &[22, 23, 24]),
    ("smoke_source", &[12, 16, 24, 25]),
    ("air_middle", &[2, 12]),
    ("air_curl", &[4, 12]),
    ("air_force", &[0, 1, 4, 5, 6, 10, 11, 12]),
    ("air_push", &[1, 2, 3, 10, 12, 21]),
    ("air_spread", &[0, 2, 6, 14, 15]),
    ("air_settle", &[2, 12, 14, 21]),
    ("air_carry", &[0, 2, 4, 12]),
    ("air_sharpen", &[0, 2, 3, 4, 12]),
    ("map_carry", &[0, 4, 8, 9, 12, 13]),
    ("gas_list", &[0, 4, 16, 17, 18, 19]),
    ("gas_forget", &[16]),
    ("gas_carry", &[0, 1, 4, 6, 8, 9, 10, 12, 20]),
    ("gas_react", &[0, 1, 4, 6, 7, 8, 9, 10, 11, 12, 16, 20, 21]),
    ("ember_step", &[0, 1, 4, 6, 10, 26]),
];

#[cfg(any(
    target_os = "macos",
    all(feature = "desktop-vulkan", any(windows, target_os = "linux"))
))]
pub(in crate::fx) fn build(ctx: &GpuContext) {
    SmokePipelines::new(ctx).solve.build(ctx);
}

impl SmokePipelines {
    pub(super) fn new(ctx: &GpuContext) -> Self {
        let device = &ctx.device;
        let module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("fx-smoke"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../../fx_smoke.wgsl").into()),
        });
        let splat_module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("fx-smoke-splat"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../../fx_smoke_splat.wgsl").into()),
        });
        let uniform = |has_dynamic_offset| wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset,
            min_binding_size: None,
        };
        let step = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx-smoke-step"),
            entries: &[entry(0, uniform(true))],
        });
        let splat = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx-smoke-splat"),
            entries: &[
                buffer_entry(0, true),
                buffer_entry(1, false),
                entry(2, uniform(false)),
            ],
        });
        let splat_layout = ctx.effect_layout("fx-smoke-splat", &[&splat]);
        let groups = KERNELS.map(|(name, bindings)| {
            let entries: Vec<_> = bindings.iter().map(|b| entry_of(*b)).collect();
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(name),
                entries: &entries,
            })
        });
        let layouts: [wgpu::PipelineLayout; 17] =
            std::array::from_fn(|k| ctx.effect_layout(KERNELS[k].0, &[&groups[k], &step]));
        let kernels: [_; 18] = crate::compiling::kernels(
            ctx,
            &Default::default(),
            std::array::from_fn(|k| match KERNELS.get(k) {
                Some((name, _)) => (*name, &module, &layouts[k]),
                None => ("smoke_splat", &splat_module, &splat_layout),
            }),
        );
        let [wipe, solids, source, middle, curl, force, push, spread, settle, carry, sharpen, maps, list, forget, gas_carry, react, embers] =
            groups;
        let [k_wipe, k_solids, k_source, k_middle, k_curl, k_force, k_push, k_spread, k_settle, k_carry, k_sharpen, k_maps, k_list, k_forget, k_gas_carry, k_react, k_embers, k_splat] =
            kernels;
        let sampler = |mode| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("fx-smoke"),
                address_mode_u: mode,
                address_mode_v: mode,
                address_mode_w: mode,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            })
        };
        Self {
            step,
            solve: solve::SolvePipelines::new(ctx),
            wipe: (wipe, k_wipe),
            solids: (solids, k_solids),
            source: (source, k_source),
            middle: (middle, k_middle),
            curl: (curl, k_curl),
            force: (force, k_force),
            push: (push, k_push),
            spread: (spread, k_spread),
            settle: (settle, k_settle),
            carry: (carry, k_carry),
            sharpen: (sharpen, k_sharpen),
            maps: (maps, k_maps),
            list: (list, k_list),
            forget: (forget, k_forget),
            gas_carry: (gas_carry, k_gas_carry),
            react: (react, k_react),
            embers: (embers, k_embers),
            splat: (splat, k_splat),
            stir: noise::stir(ctx),
            clamped: sampler(wgpu::AddressMode::ClampToEdge),
            wrapped: sampler(wgpu::AddressMode::Repeat),
        }
    }
}
