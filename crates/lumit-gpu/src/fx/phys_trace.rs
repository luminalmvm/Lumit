use crate::own_shader::OwnShaders as _;
use lumit_budget::{Reservation, Tier};
use wgpu::util::DeviceExt;

use super::phys_pipes::PhysPipes;
use crate::{GpuContext};

const STORAGE_BUFFERS: u32 = 11;

pub struct TracePipe {
    layout: wgpu::BindGroupLayout,
    pub pipeline: wgpu::ComputePipeline,
    blank: wgpu::Texture,
}

pub struct TraceSoon {
    layout: wgpu::BindGroupLayout,
    pipeline: crate::compiling::Compiling<wgpu::ComputePipeline>,
}

pub struct TraceState {
    pub(super) buffer: wgpu::Buffer,
    _held: Reservation,
}

pub struct Traced<'a> {
    pub pipe: &'a TracePipe,
    pub group: &'a wgpu::BindGroup,
    pub state: &'a TraceState,
    pub per_cut: u32,
    pub alive: u32,
}

pub struct TraceInputs<'a> {
    pub light: &'a wgpu::Buffer,
    pub queue: &'a wgpu::Buffer,
    pub view: &'a wgpu::Buffer,
    pub look: &'a [u8],
    pub heat: &'a wgpu::Texture,
    pub lit: &'a wgpu::Buffer,
    pub occluder: Option<&'a wgpu::Texture>,
}

fn entry(binding: u32, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty,
        count: None,
    }
}

fn buffer(ty: wgpu::BufferBindingType) -> wgpu::BindingType {
    wgpu::BindingType::Buffer {
        ty,
        has_dynamic_offset: false,
        min_binding_size: None,
    }
}

const PICTURE: wgpu::BindingType = wgpu::BindingType::Texture {
    sample_type: wgpu::TextureSampleType::Float { filterable: false },
    view_dimension: wgpu::TextureViewDimension::D2,
    multisampled: false,
};

#[must_use]
pub fn source(words: &str, parts: u32) -> String {
    let draw = [
        include_str!("../fx_phys_light.wgsl"),
        include_str!("../fx_phys_lit.wgsl"),
        include_str!("../fx_phys_splat.wgsl"),
    ]
    .concat()
    .replace("@group(0)", "@group(1)")
    .replace("phys_deposit(", "phys_light_lay(")
    .replace("phys_finite(", "phys_light_finite(")
    .replace("PHYS_EMBER", "PHYS_LIGHT_EMBER");
    [
        words,
        include_str!("../fx_phys_common.wgsl"),
        include_str!("../fx_phys_air.wgsl"),
        include_str!("../fx_phys_limbs.wgsl"),
        &super::phys_pipes::step_source(parts),
        &draw,
        include_str!("../fx_phys_trace.wgsl"),
    ]
    .concat()
}

impl TracePipe {
    #[must_use]
    pub fn new(
        ctx: &GpuContext,
        pipes: &PhysPipes,
        words: &str,
        parts: u32,
        stop: &dyn Fn() -> bool,
    ) -> Option<Self> {
        let soon = pipes
            .trace
            .lock()
            .ok()
            .and_then(|mut t| t.take_if(|(p, _)| *p == parts))
            .map(|(_, soon)| soon)
            .or_else(|| Self::start(ctx, &pipes.step_layout, words, parts))?;
        let pipeline = match soon.pipeline.wait_or(stop) {
            Ok(made) => made,
            Err(pipeline) => {
                if let Ok(mut t) = pipes.trace.lock() {
                    *t = Some((
                        parts,
                        TraceSoon {
                            layout: soon.layout,
                            pipeline,
                        },
                    ));
                }
                return None;
            }
        };
        let blank = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("fx-phys-trace-blank"),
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
        Some(Self {
            layout: soon.layout,
            pipeline,
            blank,
        })
    }

    pub(super) fn start(
        ctx: &GpuContext,
        step_layout: &wgpu::BindGroupLayout,
        words: &str,
        parts: u32,
    ) -> Option<TraceSoon> {
        let device = &ctx.device;
        let more = if parts & super::phys_pipes::STEP_BEHAVIOURS != 0 {
            2
        } else {
            0
        };
        if device.limits().max_storage_buffers_per_shader_stage < STORAGE_BUFFERS + more {
            return None;
        }
        let module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("fx-phys-trace"),
            source: wgpu::ShaderSource::Wgsl(source(words, parts).into()),
        });
        let storage = buffer(wgpu::BufferBindingType::Storage { read_only: false });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx-phys-trace"),
            entries: &[
                entry(8, storage),
                entry(9, storage),
                entry(10, buffer(wgpu::BufferBindingType::Uniform)),
                entry(14, buffer(wgpu::BufferBindingType::Uniform)),
                entry(15, PICTURE),
                entry(18, PICTURE),
                entry(
                    29,
                    buffer(wgpu::BufferBindingType::Storage { read_only: true }),
                ),
            ],
        });
        let pipeline = super::phys_pipes::compile_with(
            device,
            &module,
            &[step_layout, &layout],
            "phys_step",
            super::phys_pipes::step_constants(parts),
        );
        Some(TraceSoon { layout, pipeline })
    }

    #[must_use]
    pub fn group(&self, ctx: &GpuContext, at: &TraceInputs<'_>) -> wgpu::BindGroup {
        let look = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-phys-trace-look"),
                contents: at.look,
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let heat = at.heat.create_view(&Default::default());
        let occluder = at
            .occluder
            .unwrap_or(&self.blank)
            .create_view(&Default::default());
        let bind = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-phys-trace"),
            layout: &self.layout,
            entries: &[
                bind(8, at.queue.as_entire_binding()),
                bind(9, at.light.as_entire_binding()),
                bind(10, at.view.as_entire_binding()),
                bind(14, look.as_entire_binding()),
                bind(15, wgpu::BindingResource::TextureView(&heat)),
                bind(18, wgpu::BindingResource::TextureView(&occluder)),
                bind(29, at.lit.as_entire_binding()),
            ],
        })
    }
}

impl TraceState {
    #[must_use]
    pub fn new(ctx: &GpuContext, bytes: u64) -> Option<Self> {
        let held = ctx.ledger().reserve(Tier::Vram, bytes).ok()?;
        let buffer = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fx-phys-trace-state"),
            size: bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Some(Self {
            buffer,
            _held: held,
        })
    }

    #[must_use]
    pub fn bytes(&self) -> u64 {
        self.buffer.size()
    }
}
