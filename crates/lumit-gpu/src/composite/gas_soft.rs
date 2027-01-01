use super::gas::Paced;
use super::{CompositeLayer, Compositor};
use crate::fx::cloud::{shader_source, Gas};
use crate::fx::volumetric::lens::LensFx;
use crate::mesh::ModelPicture;
use crate::{own_shader::OwnShaders as _, pipeline_cache::DevicePipelines as _, GpuContext};
use glam::{Mat3, Mat4, Vec3};
use wgpu::util::DeviceExt;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const SUMS: [wgpu::TextureFormat; 2] = [
    wgpu::TextureFormat::Rgba32Float,
    wgpu::TextureFormat::R32Float,
];
const BLOCK: u32 = 1024;
const CLEAR: wgpu::Color = wgpu::Color {
    r: 0.0,
    g: 0.0,
    b: 0.0,
    a: 1.0,
};
const FARTHEST: [u8; 8] = [0xff, 0x7b, 0xff, 0x7b, 0xff, 0x7b, 0xff, 0x7b];

pub(super) struct Soft {
    pub(super) layout: wgpu::BindGroupLayout,
    front_layout: wgpu::BindGroupLayout,
    front: wgpu::RenderPipeline,
    part: wgpu::RenderPipeline,
    lens: LensFx,
    farthest: wgpu::Texture,
}

#[derive(Clone, Copy)]
pub(super) enum Front<'a> {
    Base,
    Plane(&'a [[f32; 4]; 4]),
    Moving(&'a [[f32; 4]; 4], [u32; 4]),
    Depth(&'a wgpu::Texture),
}

fn over_w(front: Front<'_>, (w, h): (f32, f32)) -> [f32; 4] {
    match front {
        Front::Base => [0.0; 4],
        Front::Depth(_) => [0.0, 0.0, 0.0, 2.0],
        Front::Plane(m) | Front::Moving(m, _) => {
            let m = Mat4::from_cols_array_2d(m);
            let part = |k: usize| Vec3::new(m.col(k).x, m.col(k).y, m.col(k).w);
            let to_screen = Mat3::from_cols(part(0), part(1), part(3));
            let row = if to_screen.determinant().abs() > 1e-20 {
                to_screen.inverse().row(2)
            } else {
                Vec3::ZERO
            };
            [
                2.0 * row.x / w,
                -2.0 * row.y / h,
                row.z - row.x + row.y,
                1.0,
            ]
        }
    }
}

fn bounds(front: Front<'_>, (w, h): (u32, u32), room: f32) -> [u32; 4] {
    let whole = [0, 0, w, h];
    let m = match front {
        Front::Plane(m) => Mat4::from_cols_array_2d(m),
        Front::Moving(_, [x0, y0, x1, y1]) => {
            let room = room.ceil() as u32;
            let even = |v: u32| v.saturating_sub(room) & !1;
            let (x, y) = (even(x0), even(y0));
            return [x, y, (x1 + room).min(w) - x, (y1 + room).min(h) - y];
        }
        Front::Base | Front::Depth(_) => return whole,
    };
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for (u, v) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
        let p = m.col(0) * u + m.col(1) * v + m.col(3);
        if p.w <= 1e-3 {
            return whole;
        }
        let at = [
            (p.x / p.w * 0.5 + 0.5) * w as f32,
            (0.5 - p.y / p.w * 0.5) * h as f32,
        ];
        for k in 0..2 {
            lo[k] = lo[k].min(at[k] - room);
            hi[k] = hi[k].max(at[k] + room);
        }
    }
    let end = |v: f32, most: u32| v.clamp(0.0, most as f32) as u32;
    let (x, y) = (end(lo[0], w), end(lo[1], h));
    [
        x,
        y,
        end(hi[0].ceil(), w).saturating_sub(x),
        end(hi[1].ceil(), h).saturating_sub(y),
    ]
}

impl Soft {
    pub(super) fn new(ctx: &GpuContext, gas: &Gas) -> Self {
        let device = &ctx.device;
        let seen = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let uniform = wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("composite-gas-soft"),
            entries: &[entry(0, seen), entry(1, uniform)],
        });
        let front_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cloud-front"),
            entries: &[
                entry(0, uniform),
                entry(1, seen),
                entry(2, seen),
                entry(3, seen),
            ],
        });
        let module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("cloud-front"),
            source: wgpu::ShaderSource::Wgsl(
                shader_source("", include_str!("../cloud_front.wgsl")).into(),
            ),
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cloud-front"),
            bind_group_layouts: &[&front_layout, &gas.layout],
            push_constant_ranges: &[],
        });
        let made = |formats: [wgpu::TextureFormat; 2]| {
            let into = formats.map(|format| {
                Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })
            });
            device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("cloud-front"),
                layout: Some(&pl),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs_front"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs_front"),
                    targets: &into,
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview: None,
                cache: None,
            })
        };
        let (front, part) = (made([FORMAT; 2]), made(SUMS));
        let farthest = device.create_texture_with_data(
            &ctx.queue,
            &wgpu::TextureDescriptor {
                label: Some("cloud-front-none"),
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &FARTHEST,
        );
        Self {
            layout,
            front_layout,
            front,
            part,
            lens: LensFx::new(ctx),
            farthest,
        }
    }
}

fn target(
    ctx: &GpuContext,
    format: wgpu::TextureFormat,
    (width, height): (u32, u32),
) -> wgpu::Texture {
    ctx.charge_vram(crate::texture_bytes(format, width, height));
    ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("cloud-front"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

impl Compositor {
    pub(super) fn gas_fronts<'a>(
        &self,
        ctx: &GpuContext,
        gas: Option<&Gas>,
        size: (u32, u32),
        layers: impl Iterator<Item = (&'a CompositeLayer<'a>, Option<&'a ModelPicture>, Mat4)>,
    ) -> Vec<Option<wgpu::BindGroup>> {
        let Some(gas) = gas.filter(|g| g.ahead()) else {
            return Vec::new();
        };
        layers
            .map(|(l, model, matrix)| {
                let plane = matrix.to_cols_array_2d();
                let front = match model {
                    Some(m) => Front::Depth(&m.depth),
                    None if l.three_d => Front::Plane(&plane),
                    None => return None,
                };
                Some(self.gas_front(ctx, gas, &gas.group, size, front))
            })
            .collect()
    }

    pub(super) fn gas_front(
        &self,
        ctx: &GpuContext,
        gas: &Gas,
        group: &wgpu::BindGroup,
        size: (u32, u32),
        front: Front<'_>,
    ) -> wgpu::BindGroup {
        let soft = self.gas_soft(ctx, gas);
        let lens = gas.lens.unwrap_or_default();
        let [left, top, wide, tall] = bounds(front, size, lens.widest);
        let held = (wide.max(1), tall.max(1));
        let (light, middle) = (target(ctx, FORMAT, held), target(ctx, FORMAT, held));
        let views = [&light, &middle].map(|t| t.create_view(&Default::default()));
        let uniform = |[x, y]: [u32; 2], turn: [f32; 4]| {
            ctx.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("cloud-front"),
                    contents: bytemuck::bytes_of(&[
                        over_w(front, (size.0 as f32, size.1 as f32)),
                        [x as f32, y as f32, 0.0, 0.0],
                        turn,
                    ]),
                    usage: wgpu::BufferUsages::UNIFORM,
                })
        };
        let whole = uniform([left, top], [0.0; 4]);
        let depth = match front {
            Front::Depth(depth) => depth,
            _ => &soft.farthest,
        }
        .create_view(&Default::default());
        let none = soft.farthest.create_view(&Default::default());
        let n = gas.samples;
        let block = (wide.min(BLOCK), tall.min(BLOCK));
        let pixels = u64::from(block.0) * u64::from(block.1);
        let sums: Option<[[wgpu::TextureView; 2]; 2]> =
            (pixels > 0 && self.gas_marches(pixels) < n).then(|| {
                [(); 2]
                    .map(|()| SUMS.map(|f| target(ctx, f, block).create_view(&Default::default())))
            });
        let tiles = match sums {
            Some(_) => (0..tall)
                .step_by(BLOCK as usize)
                .flat_map(|y| (0..wide).step_by(BLOCK as usize).map(move |x| [x, y]))
                .collect(),
            None => vec![[0, 0]],
        };
        for (k, &[x, y]) in tiles.iter().enumerate() {
            let (w, h) = match sums {
                Some(_) => ((wide - x).min(BLOCK), (tall - y).min(BLOCK)),
                None => (wide, tall),
            };
            let (mut from, mut turn) = (0, 0);
            while from < n {
                let most = match sums {
                    Some(_) => self.gas_marches(u64::from(w) * u64::from(h)),
                    None => n,
                };
                let to = n.min(from.saturating_add(most));
                let last = to == n;
                let kept = sums.as_ref().map(|s| &s[turn % 2]);
                let (at, off) = if last {
                    ([left, top], [x as f32, y as f32])
                } else {
                    ([left + x, top + y], [0.0; 2])
                };
                let part = uniform(at, [from as f32, to as f32, off[0], off[1]]);
                let seen =
                    |k: usize| wgpu::BindingResource::TextureView(kept.map_or(&none, |v| &v[k]));
                let own = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("cloud-front"),
                    layout: &soft.front_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: part.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(&depth),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: seen(0),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: seen(1),
                        },
                    ],
                });
                let into = match &sums {
                    Some(s) if !last => &s[(turn + 1) % 2],
                    _ => &views,
                };
                let paced = Paced {
                    targets: &[(&into[0], CLEAR), (&into[1], wgpu::Color::TRANSPARENT)],
                    within: if last { [x, y, w, h] } else { [0, 0, w, h] },
                    marches: u64::from(to - from),
                    clear: !last || k == 0,
                };
                self.gas_paced(ctx, &paced, |pass| {
                    pass.set_pipeline(if last { &soft.front } else { &soft.part });
                    pass.set_bind_group(0, &own, &[]);
                    pass.set_bind_group(1, group, &[]);
                    pass.draw(0..3, 0..1);
                });
                (from, turn) = (to, turn + 1);
            }
        }
        let numbers = [lens.reach, lens.focus, lens.widest, 0.0, 1.0, 0.0, 0.0, 0.0];
        let blurred = match gas.lens {
            Some(_) => soft
                .lens
                .soft(ctx, (&light, &middle, &soft.farthest), numbers),
            None => light,
        };
        ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("composite-gas-soft"),
            layout: &soft.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(
                        &blurred.create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: whole.as_entire_binding(),
                },
            ],
        })
    }
}
