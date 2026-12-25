use crate::own_shader::OwnShaders as _;
use wgpu::util::DeviceExt;

use crate::{GpuContext};

pub const MOST_LIGHTS: usize = 4;
const SIDE: u32 = 32;
const CELLS: u32 = SIDE * SIDE * SIDE;
const LANES: u32 = 64;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum LitKind {
    #[default]
    Parallel,
    Spot,
    Point,
    Ambient,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LitLight {
    pub kind: LitKind,
    pub pos: [f32; 3],
    pub dir: [f32; 3],
    pub colour: [f32; 3],
    pub cos_outer: f32,
    pub cos_inner: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Beam {
    pub width: f32,
    pub soft: f32,
    pub rays: f32,
    pub lamp: f32,
    pub centre: [f32; 3],
    pub seed: u32,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct LitScene {
    pub tint: [f32; 3],
    pub sun: [f32; 3],
    pub beam: Beam,
    pub forward: [f32; 3],
    pub lights: Vec<LitLight>,
    pub shadow: f32,
    pub albedo_luma: f32,
}

fn four(v: [f32; 3], w: f32) -> [f32; 4] {
    [v[0], v[1], v[2], w]
}

impl LitScene {
    #[must_use]
    pub fn volumes(&self) -> u32 {
        if self.shadow > 0.0 {
            self.lights.len().clamp(1, MOST_LIGHTS) as u32
        } else {
            0
        }
    }

    fn words(&self) -> Vec<f32> {
        let lights = &self.lights[..self.lights.len().min(MOST_LIGHTS)];
        let b = &self.beam;
        let mut head: Vec<[f32; 4]> = vec![
            four(self.tint, lights.len() as f32),
            four(self.sun, self.shadow),
            [b.width, b.soft, b.rays, b.lamp],
            four(b.centre, f32::from_bits(b.seed)),
            four(self.forward, if self.shadow > 0.0 { 1.0 } else { 0.0 }),
        ];
        for i in 0..MOST_LIGHTS {
            let l = lights.get(i).copied().unwrap_or_default();
            head.push(four(l.pos, l.kind as u32 as f32));
            head.push(four(l.dir, l.cos_outer));
            head.push(four(l.colour, l.cos_inner));
        }
        head.push([0.0; 4]);
        head.push([0.0, 0.0, 0.0, self.volumes() as f32]);
        head.push([self.albedo_luma, 0.0, 0.0, 0.0]);
        let mut words: Vec<f32> = head.into_iter().flatten().collect();
        words.resize(words.len() + (self.volumes() * CELLS) as usize, 1.0);
        words
    }

    #[must_use]
    pub fn buffer(&self, ctx: &GpuContext) -> wgpu::Buffer {
        ctx.device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-phys-lit"),
                contents: bytemuck::cast_slice(&self.words()),
                usage: wgpu::BufferUsages::STORAGE,
            })
    }
}

pub struct HazeShadow {
    layout: wgpu::BindGroupLayout,
    reading: wgpu::BindGroupLayout,
    bounds: wgpu::ComputePipeline,
    frame: wgpu::ComputePipeline,
    deposit: wgpu::ComputePipeline,
    blur: wgpu::ComputePipeline,
    march: wgpu::ComputePipeline,
    sigma: wgpu::Buffer,
    blurred: wgpu::Buffer,
    extent: wgpu::Buffer,
}

fn entry(binding: u32, read_only: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn spread(threads: u32) -> (u32, u32) {
    let g = threads.div_ceil(LANES).max(1);
    (g.min(65_535), g.div_ceil(65_535))
}

impl HazeShadow {
    #[must_use]
    pub fn new(ctx: &GpuContext) -> Self {
        let device = &ctx.device;
        let module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("fx-phys-dust"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("../fx_phys_common.wgsl"),
                    include_str!("../fx_phys_dust.wgsl")
                )
                .into(),
            ),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx-phys-dust"),
            entries: &[
                entry(13, true),
                entry(29, false),
                entry(30, false),
                entry(31, false),
                entry(32, false),
            ],
        });
        let reading = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx-phys-dust-read"),
            entries: &[
                entry(13, true),
                entry(29, false),
                entry(31, false),
                entry(32, false),
                entry(33, true),
            ],
        });
        let pipeline = |name: &'static str, layout: &wgpu::BindGroupLayout| {
            super::phys_pipes::compile(device, &module, &[layout], name)
        };
        let (bounds, frame, deposit, blur, march) = (
            pipeline("phys_dust_bounds_pass", &layout),
            pipeline("phys_dust_frame", &layout),
            pipeline("phys_haze_gather", &layout),
            pipeline("phys_dust_blur_pass", &reading),
            pipeline("phys_haze_trace", &layout),
        );
        let storage = |label, size| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        Self {
            bounds: bounds.wait(),
            frame: frame.wait(),
            deposit: deposit.wait(),
            blur: blur.wait(),
            march: march.wait(),
            layout,
            reading,
            sigma: storage("fx-phys-dust-sigma", u64::from(CELLS) * 4),
            blurred: storage("fx-phys-dust-blur", u64::from(CELLS) * 4),
            extent: storage("fx-phys-dust-bounds", 32),
        }
    }

    pub fn build(
        &self,
        ctx: &GpuContext,
        lit: &wgpu::Buffer,
        volumes: u32,
        state: &wgpu::Buffer,
        slots: u32,
    ) {
        if volumes == 0 {
            return;
        }
        let start: [u32; 8] = [u32::MAX, u32::MAX, u32::MAX, 0, 0, 0, 0, 0];
        let start = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-phys-dust-start"),
                contents: bytemuck::cast_slice(&start),
                usage: wgpu::BufferUsages::COPY_SRC,
            });
        let group = |layout: &wgpu::BindGroupLayout, sigma: u32| {
            ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fx-phys-dust"),
                layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 13,
                        resource: state.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 29,
                        resource: lit.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: sigma,
                        resource: self.sigma.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 31,
                        resource: self.blurred.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 32,
                        resource: self.extent.as_entire_binding(),
                    },
                ],
            })
        };
        let (group, reading) = (group(&self.layout, 30), group(&self.reading, 33));
        let mut enc = ctx.encoder("fx-phys-dust");
        enc.clear_buffer(&self.sigma, 0, None);
        enc.copy_buffer_to_buffer(&start, 0, &self.extent, 0, 32);
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("fx-phys-dust"),
            timestamp_writes: None,
        });
        pass.set_bind_group(0, &group, &[]);
        let (x, y) = spread(slots);
        let (cx, cy) = spread(CELLS);
        let (mx, my) = spread(CELLS * volumes);
        pass.set_pipeline(&self.bounds);
        pass.dispatch_workgroups(x, y, 1);
        pass.set_pipeline(&self.frame);
        pass.dispatch_workgroups(1, 1, 1);
        pass.set_pipeline(&self.deposit);
        pass.dispatch_workgroups(x, y, 1);
        pass.set_bind_group(0, &reading, &[]);
        pass.set_pipeline(&self.blur);
        pass.dispatch_workgroups(cx, cy, 1);
        pass.set_bind_group(0, &group, &[]);
        pass.set_pipeline(&self.march);
        pass.dispatch_workgroups(mx, my, 1);
    }
}
