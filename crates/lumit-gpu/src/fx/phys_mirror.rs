use crate::own_shader::OwnShaders as _;
use wgpu::util::DeviceExt;

use super::phys_draw::StatePick;
use super::phys_floor::{FloorState, FloorTarget, Surface};
use super::phys_pipes::PhysCollider;
use crate::{GpuContext};

const LANES: u32 = 64;

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct MirrorArgs {
    pub plane: [f32; 4],
    pub f0: f32,
    pub f90: f32,
    pub falloff: f32,
    pub rough: f32,
    pub streak: f32,
    pub haze: f32,
    pub count: u32,
    pub floor: u32,
    pub cards: u32,
    pub pad: [u32; 3],
}

pub struct Mirror {
    layout: wgpu::BindGroupLayout,
    state: wgpu::ComputePipeline,
    jobs: wgpu::ComputePipeline,
    blank: wgpu::Texture,
}

fn entry(binding: u32, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty,
        count: None,
    }
}

fn buffer(read_only: bool) -> wgpu::BindingType {
    wgpu::BindingType::Buffer {
        ty: wgpu::BufferBindingType::Storage { read_only },
        has_dynamic_offset: false,
        min_binding_size: None,
    }
}

const UNIFORM: wgpu::BindingType = wgpu::BindingType::Buffer {
    ty: wgpu::BufferBindingType::Uniform,
    has_dynamic_offset: false,
    min_binding_size: None,
};

const PICTURE: wgpu::BindingType = wgpu::BindingType::Texture {
    sample_type: wgpu::TextureSampleType::Float { filterable: false },
    view_dimension: wgpu::TextureViewDimension::D2,
    multisampled: false,
};

fn bind<'a>(binding: u32, resource: wgpu::BindingResource<'a>) -> wgpu::BindGroupEntry<'a> {
    wgpu::BindGroupEntry { binding, resource }
}

fn spread(threads: u32) -> (u32, u32) {
    let g = threads.div_ceil(LANES).max(1);
    (g.min(65_535), g.div_ceil(65_535))
}

impl Mirror {
    #[must_use]
    pub fn new(ctx: &GpuContext) -> Self {
        let device = &ctx.device;
        let module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("fx-phys-mirror"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("../fx_phys_common.wgsl"),
                    include_str!("../fx_phys_light.wgsl"),
                    include_str!("../fx_phys_lit.wgsl"),
                    include_str!("../fx_phys_splat.wgsl"),
                    include_str!("../fx_phys_state.wgsl"),
                    include_str!("../fx_phys_floor.wgsl"),
                    include_str!("../fx_phys_surface.wgsl"),
                    include_str!("../fx_phys_mirror.wgsl")
                )
                .into(),
            ),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx-phys-mirror"),
            entries: &[
                entry(8, buffer(false)),
                entry(9, buffer(false)),
                entry(10, UNIFORM),
                entry(13, buffer(true)),
                entry(14, UNIFORM),
                entry(15, PICTURE),
                entry(16, UNIFORM),
                entry(18, PICTURE),
                entry(23, buffer(true)),
                entry(24, buffer(true)),
                entry(25, UNIFORM),
                entry(26, buffer(true)),
                entry(28, UNIFORM),
                entry(29, buffer(true)),
            ],
        });
        let pipeline =
            |name: &'static str| super::phys_pipes::compile(device, &module, &[&layout], name);
        let (state, jobs) = (pipeline("phys_mirror_state"), pipeline("phys_mirror_jobs"));
        let blank = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("fx-phys-mirror-blank"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        Self {
            state: state.wait(),
            jobs: jobs.wait(),
            layout,
            blank,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn put(
        &self,
        ctx: &GpuContext,
        queue: &wgpu::Buffer,
        args: &MirrorArgs,
        surface: &Surface,
        state: &FloorState<'_>,
        jobs: Option<(&wgpu::Buffer, u32)>,
        cards: &[PhysCollider],
        masks: &[u8],
        target: &FloorTarget<'_>,
    ) {
        let device = &ctx.device;
        let init = |label, contents: &[u8], usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage,
            })
        };
        let uniform = wgpu::BufferUsages::UNIFORM;
        let storage = wgpu::BufferUsages::STORAGE;
        let look = init("fx-phys-mirror-look", state.look, uniform);
        let pick = init(
            "fx-phys-mirror-pick",
            bytemuck::bytes_of(&StatePick {
                first: 0,
                count: state.slots,
                ..state.pick
            }),
            uniform,
        );
        let none = [PhysCollider::default()];
        let card_list = init(
            "fx-phys-mirror-cards",
            bytemuck::cast_slice(if cards.is_empty() { &none } else { cards }),
            storage,
        );
        let mask_list = init(
            "fx-phys-mirror-masks",
            bytemuck::cast_slice(&super::phys_floor::mask_words(masks)),
            storage,
        );
        let ground = init(
            "fx-phys-mirror-surface",
            bytemuck::bytes_of(surface),
            uniform,
        );
        let empty = init("fx-phys-mirror-nojobs", &[0u8; 64], storage);
        let (job_list, batch_count) = jobs.unwrap_or((&empty, 0));
        let at = init(
            "fx-phys-mirror-args",
            bytemuck::bytes_of(&MirrorArgs {
                count: batch_count,
                ..*args
            }),
            uniform,
        );
        let heat = state.heat.create_view(&Default::default());
        let occluder = target
            .occluder
            .unwrap_or(&self.blank)
            .create_view(&Default::default());
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-phys-mirror"),
            layout: &self.layout,
            entries: &[
                bind(8, queue.as_entire_binding()),
                bind(9, target.light.as_entire_binding()),
                bind(10, target.view.as_entire_binding()),
                bind(13, state.state.as_entire_binding()),
                bind(14, look.as_entire_binding()),
                bind(15, wgpu::BindingResource::TextureView(&heat)),
                bind(16, pick.as_entire_binding()),
                bind(18, wgpu::BindingResource::TextureView(&occluder)),
                bind(23, card_list.as_entire_binding()),
                bind(24, mask_list.as_entire_binding()),
                bind(25, ground.as_entire_binding()),
                bind(26, job_list.as_entire_binding()),
                bind(28, at.as_entire_binding()),
                bind(29, state.lit.as_entire_binding()),
            ],
        });
        let mut enc = ctx.encoder("fx-phys-mirror");
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("fx-phys-mirror"),
            timestamp_writes: None,
        });
        pass.set_bind_group(0, &group, &[]);
        if state.slots > 0 {
            let (x, y) = spread(state.slots);
            pass.set_pipeline(&self.state);
            pass.dispatch_workgroups(x, y, 1);
        }
        if batch_count > 0 {
            let (x, y) = spread(batch_count);
            pass.set_pipeline(&self.jobs);
            pass.dispatch_workgroups(x, y, 1);
        }
    }
}
