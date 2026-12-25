use crate::own_shader::OwnShaders as _;
use wgpu::util::DeviceExt;

use crate::{GpuContext};

pub const MAP_SIDE: u32 = 256;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct MapPass {
    w: u32,
    h: u32,
    from: u32,
    pad: u32,
    contrast: f32,
    threshold: f32,
    pad2: [f32; 2],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct LayerDraw {
    pub inv: [[f32; 4]; 3],
    pub size: [f32; 4],
    pub wear: [f32; 4],
    pub bbox: [f32; 4],
    pub seed: [u32; 4],
}

#[derive(Debug, Clone, PartialEq)]
pub struct MapCells {
    pub w: u32,
    pub h: u32,
    pub cells: Vec<u32>,
}

pub struct PhysMap {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::ComputePipeline,
    draw_layout: wgpu::BindGroupLayout,
    draw_pipeline: wgpu::ComputePipeline,
    stack_layout: wgpu::BindGroupLayout,
    stack_pipeline: wgpu::ComputePipeline,
    format: wgpu::TextureFormat,
}

#[must_use]
pub fn map_size(w: u32, h: u32, resolution: u32) -> (u32, u32) {
    let limit = MAP_SIDE << resolution.min(2);
    let k = (f64::from(limit) / f64::from(w.max(h).max(1))).min(1.0);
    let side = |n: u32| ((f64::from(n) * k) as u32).max(1);
    (side(w), side(h))
}

#[derive(Clone)]
pub enum OwnLight {
    None,
    All,
    Part(wgpu::Texture),
}

impl OwnLight {
    fn code(&self) -> u32 {
        match self {
            Self::None => 0,
            Self::All => 1,
            Self::Part(_) => 2,
        }
    }

    #[must_use]
    pub fn part(&self) -> Option<&wgpu::Texture> {
        match self {
            Self::Part(share) => Some(share),
            Self::None | Self::All => None,
        }
    }
}

pub enum StackBase<'a> {
    Original([f32; 3]),
    Plane([f32; 3]),
    Scene(&'a wgpu::Texture),
}

impl PhysMap {
    #[must_use]
    pub fn new(ctx: &GpuContext) -> Self {
        let device = &ctx.device;
        let module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("fx-phys-map"),
            source: wgpu::ShaderSource::Wgsl(
                super::at_depth(
                    ctx.working(),
                    concat!(
                        include_str!("../fx_blend_core.wgsl"),
                        include_str!("../fx_phys_map.wgsl")
                    ),
                )
                .into(),
            ),
        });
        let format = ctx.working();
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty,
            count: None,
        };
        let uniform = wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let picture = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx-phys-map"),
            entries: &[
                entry(0, uniform),
                entry(1, picture),
                entry(
                    2,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
            ],
        });
        let draw_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx-phys-layer"),
            entries: &[
                entry(3, uniform),
                entry(4, picture),
                entry(5, picture),
                entry(
                    6,
                    wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                ),
            ],
        });
        let stack_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx-phys-stack"),
            entries: &[
                entry(7, uniform),
                entry(8, picture),
                entry(9, picture),
                entry(10, picture),
                entry(11, picture),
                entry(
                    12,
                    wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                ),
                entry(
                    13,
                    wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::R32Float,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                ),
                entry(14, picture),
                entry(15, picture),
                entry(
                    16,
                    wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::R32Float,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                ),
            ],
        });
        let pipeline = |entry: &'static str, layout: &wgpu::BindGroupLayout| {
            super::phys_pipes::compile(device, &module, &[layout], entry).wait()
        };
        Self {
            pipeline: pipeline("phys_map", &layout),
            draw_pipeline: pipeline("phys_layer", &draw_layout),
            stack_pipeline: pipeline("phys_stack", &stack_layout),
            layout,
            draw_layout,
            stack_layout,
            format,
        }
    }

    #[must_use]
    pub fn made_for(&self, ctx: &GpuContext) -> bool {
        ctx.working() == self.format
    }

    #[must_use]
    pub fn draw(
        &self,
        ctx: &GpuContext,
        base: &wgpu::Texture,
        picture: &wgpu::Texture,
        d: &LayerDraw,
    ) -> Option<wgpu::Texture> {
        if ctx.working() != self.format {
            return None;
        }
        let (w, h) = (base.width(), base.height());
        let device = &ctx.device;
        let pass = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("fx-phys-layer-pass"),
            contents: bytemuck::bytes_of(&LayerDraw {
                size: [
                    w as f32,
                    h as f32,
                    picture.width() as f32,
                    picture.height() as f32,
                ],
                ..*d
            }),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let out = super::work_texture(ctx, w, h, "fx-phys-layer");
        let views = [base, picture, &out].map(|t| t.create_view(&Default::default()));
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-phys-layer"),
            layout: &self.draw_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: pass.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&views[0]),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&views[1]),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(&views[2]),
                },
            ],
        });
        let mut enc = ctx.encoder("fx-phys-layer");
        let mut cp = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("fx-phys-layer"),
            timestamp_writes: None,
        });
        cp.set_pipeline(&self.draw_pipeline);
        cp.set_bind_group(0, &group, &[]);
        cp.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
        drop(cp);
        drop(enc);
        Some(out)
    }

    #[must_use]
    pub fn stack(
        &self,
        ctx: &GpuContext,
        (under, base): (&wgpu::Texture, StackBase<'_>),
        mode: u32,
        (over, over_depth): (&wgpu::Texture, &wgpu::Texture),
        own: [&OwnLight; 2],
    ) -> Option<(wgpu::Texture, wgpu::Texture, OwnLight)> {
        let (plane, under_depth, original) = match base {
            StackBase::Original(plane) => (plane, None, true),
            StackBase::Plane(plane) => (plane, None, false),
            StackBase::Scene(depth) => ([0.0; 3], Some(depth), false),
        };
        let (w, h) = (over.width(), over.height());
        let size = |t: &wgpu::Texture| (t.width(), t.height()) == (w, h);
        if ctx.working() != self.format
            || !size(under)
            || !size(over_depth)
            || !under_depth.is_none_or(size)
            || !own.iter().all(|o| o.part().is_none_or(size))
        {
            return None;
        }
        let device = &ctx.device;
        let flat = if under_depth.is_none() { 1.0 } else { 0.0 };
        let pass = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("fx-phys-stack-pass"),
            contents: bytemuck::cast_slice(&[
                plane[0].to_bits(),
                plane[1].to_bits(),
                plane[2].to_bits(),
                f32::to_bits(flat),
                mode,
                u32::from(original),
                own[0].code(),
                own[1].code(),
            ]),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let out = super::work_texture(ctx, w, h, "fx-phys-stack");
        let depth = super::phys_draw::depth_texture(ctx, w, h);
        let same = match own {
            [OwnLight::None, OwnLight::None] => Some(OwnLight::None),
            [OwnLight::All, OwnLight::All] => Some(OwnLight::All),
            _ => None,
        };
        let (sw, sh) = if same.is_some() { (1, 1) } else { (w, h) };
        let share = super::phys_draw::depth_texture(ctx, sw, sh);
        let views = [
            under,
            under_depth.unwrap_or(over_depth),
            over,
            over_depth,
            &out,
            &depth,
            own[0].part().unwrap_or(over_depth),
            own[1].part().unwrap_or(over_depth),
            &share,
        ]
        .map(|t| t.create_view(&Default::default()));
        let entries: Vec<_> = views
            .iter()
            .zip(8..)
            .map(|(view, binding)| wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::TextureView(view),
            })
            .chain([wgpu::BindGroupEntry {
                binding: 7,
                resource: pass.as_entire_binding(),
            }])
            .collect();
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-phys-stack"),
            layout: &self.stack_layout,
            entries: &entries,
        });
        let mut enc = ctx.encoder("fx-phys-stack");
        let mut cp = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("fx-phys-stack"),
            timestamp_writes: None,
        });
        cp.set_pipeline(&self.stack_pipeline);
        cp.set_bind_group(0, &group, &[]);
        cp.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
        drop(cp);
        drop(enc);
        Some((out, depth, same.unwrap_or(OwnLight::Part(share))))
    }

    #[must_use]
    pub fn cells(
        &self,
        ctx: &GpuContext,
        picture: &wgpu::Texture,
        resolution: u32,
        from: u32,
        contrast: f32,
        threshold: f32,
    ) -> Option<MapCells> {
        use wgpu::BufferUsages as U;
        let (w, h) = map_size(picture.width(), picture.height(), resolution);
        let bytes = u64::from(w) * u64::from(h) * 4;
        let _buffers = ctx
            .ledger()
            .reserve(lumit_budget::Tier::Vram, bytes * 2)
            .ok()?;
        let device = &ctx.device;
        let pass = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("fx-phys-map-pass"),
            contents: bytemuck::bytes_of(&MapPass {
                w,
                h,
                from,
                contrast,
                threshold,
                ..MapPass::default()
            }),
            usage: U::UNIFORM,
        });
        let out = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fx-phys-map-cells"),
            size: bytes,
            usage: U::STORAGE | U::COPY_SRC,
            mapped_at_creation: false,
        });
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fx-phys-map-read"),
            size: bytes,
            usage: U::COPY_DST | U::MAP_READ,
            mapped_at_creation: false,
        });
        let view = picture.create_view(&wgpu::TextureViewDescriptor::default());
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-phys-map"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: pass.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: out.as_entire_binding(),
                },
            ],
        });
        {
            let mut enc = ctx.encoder("fx-phys-map");
            {
                let mut cp = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("fx-phys-map"),
                    timestamp_writes: None,
                });
                cp.set_pipeline(&self.pipeline);
                cp.set_bind_group(0, &group, &[]);
                cp.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
            }
            enc.copy_buffer_to_buffer(&out, 0, &staging, 0, bytes);
        }
        ctx.flush();
        let cells: Vec<u32> = crate::device::read_buffer(ctx, ("phys-map", w, h), &staging)?;
        (cells.len() == (w * h) as usize).then_some(MapCells { w, h, cells })
    }
}
