use crate::own_shader::OwnShaders as _;
use crate::pipeline_cache::DevicePipelines as _;
use crate::GpuContext;

use super::lens_blur::{bind_layout, Slot};

pub const GRID: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;
const LINE_MAX: u32 = 1024;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct F {
    dims: [u32; 4],
    ext: [u32; 4],
    scale: [f32; 4],
}

type Pipe = (wgpu::BindGroupLayout, wgpu::ComputePipeline);

pub(super) struct FftFx {
    stage: Pipe,
    line: Pipe,
    mul: Pipe,
}

pub(super) struct Twiddles {
    buf: wgpu::Buffer,
    len: u32,
}

impl FftFx {
    pub(super) fn new(ctx: &GpuContext) -> Self {
        let device = &ctx.device;
        let module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("fx-fft"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../fx_fft.wgsl").into()),
        });
        let compute = |entry: &str, slots: &[(u32, Slot)]| {
            let bgl = bind_layout(device, entry, slots, wgpu::ShaderStages::COMPUTE);
            let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(entry),
                bind_group_layouts: &[&bgl],
                push_constant_ranges: &[],
            });
            let pipe = device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&pl),
                module: &module,
                entry_point: Some(entry),
                compilation_options: wgpu::PipelineCompilationOptions {
                    zero_initialize_workgroup_memory: false,
                    ..Default::default()
                },
                cache: None,
            });
            (bgl, pipe)
        };
        use Slot::{Spans, Store, Tex, Uniform};
        Self {
            stage: compute(
                "fft_stage",
                &[(0, Tex), (2, Store(GRID)), (3, Uniform), (4, Spans)],
            ),
            line: compute(
                "fft_line",
                &[(0, Tex), (2, Store(GRID)), (3, Uniform), (4, Spans)],
            ),
            mul: compute(
                "fft_mul",
                &[(0, Tex), (1, Tex), (2, Store(GRID)), (3, Uniform)],
            ),
        }
    }

    pub(super) fn twiddles(ctx: &GpuContext, n: u32) -> Twiddles {
        use wgpu::util::DeviceExt;
        let n = n.max(2);
        let table: Vec<[f32; 2]> = (0..n / 2)
            .map(|k| {
                let a = -std::f64::consts::TAU * f64::from(k) / f64::from(n);
                [a.cos() as f32, a.sin() as f32]
            })
            .collect();
        let buf = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-fft-twiddles"),
                contents: bytemuck::cast_slice(&table),
                usage: wgpu::BufferUsages::STORAGE,
            });
        Twiddles { buf, len: n }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn transform(
        &self,
        ctx: &GpuContext,
        a: wgpu::Texture,
        b: wgpu::Texture,
        n: u32,
        m: u32,
        rows: u32,
        inverse: bool,
        tw: &Twiddles,
    ) -> (wgpu::Texture, wgpu::Texture) {
        let mut stages = Vec::new();
        let axis = |axis: u32, len: u32, lines: u32, out: &mut Vec<F>| {
            if len <= LINE_MAX {
                out.push(F {
                    dims: [len, len.trailing_zeros(), axis, u32::from(inverse)],
                    ext: [lines, tw.len, 1, 0],
                    scale: [0.0; 4],
                });
                return;
            }
            let mut ns = 1;
            while ns < len {
                out.push(F {
                    dims: [len, ns, axis, u32::from(inverse)],
                    ext: [lines, tw.len / (2 * ns), 0, 0],
                    scale: [0.0; 4],
                });
                ns *= 2;
            }
        };
        if inverse {
            axis(1, m, n, &mut stages);
            axis(0, n, rows, &mut stages);
        } else {
            axis(0, n, rows, &mut stages);
            axis(1, m, n, &mut stages);
        }
        let u = uniforms(ctx, &stages);
        let (mut from, mut to) = (a, b);
        for (i, s) in stages.iter().enumerate() {
            let line = s.ext[2] == 1;
            let groups = if line {
                [s.ext[0], 1]
            } else if s.dims[2] == 0 {
                [(s.dims[0] / 2).div_ceil(64), s.ext[0]]
            } else {
                [s.ext[0].div_ceil(64), s.dims[0] / 2]
            };
            let (fv, tv) = (
                from.create_view(&Default::default()),
                to.create_view(&Default::default()),
            );
            self.run(
                ctx,
                if line { &self.line } else { &self.stage },
                &[(0, &fv), (2, &tv)],
                Some(&tw.buf),
                &u,
                i,
                groups,
            );
            std::mem::swap(&mut from, &mut to);
        }
        (from, to)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn multiply(
        &self,
        ctx: &GpuContext,
        a: &wgpu::Texture,
        k: &wgpu::Texture,
        out: &wgpu::Texture,
        n: u32,
        m: u32,
    ) {
        let u = uniforms(
            ctx,
            &[F {
                dims: [n, m, 0, 0],
                ext: [0; 4],
                scale: [1.0 / (n as f32 * m as f32), 0.0, 0.0, 0.0],
            }],
        );
        let (av, kv, ov) = (
            a.create_view(&Default::default()),
            k.create_view(&Default::default()),
            out.create_view(&Default::default()),
        );
        self.run(
            ctx,
            &self.mul,
            &[(0, &av), (1, &kv), (2, &ov)],
            None,
            &u,
            0,
            [n.div_ceil(8), m.div_ceil(8)],
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn run(
        &self,
        ctx: &GpuContext,
        pipe: &Pipe,
        views: &[(u32, &wgpu::TextureView)],
        table: Option<&wgpu::Buffer>,
        u: &(wgpu::Buffer, u64),
        index: usize,
        groups: [u32; 2],
    ) {
        let mut entries: Vec<_> = views
            .iter()
            .map(|(binding, view)| wgpu::BindGroupEntry {
                binding: *binding,
                resource: wgpu::BindingResource::TextureView(view),
            })
            .collect();
        entries.push(wgpu::BindGroupEntry {
            binding: 3,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: &u.0,
                offset: index as u64 * u.1,
                size: wgpu::BufferSize::new(std::mem::size_of::<F>() as u64),
            }),
        });
        if let Some(t) = table {
            entries.push(wgpu::BindGroupEntry {
                binding: 4,
                resource: t.as_entire_binding(),
            });
        }
        let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-fft"),
            layout: &pipe.0,
            entries: &entries,
        });
        let mut enc = ctx.encoder("fx-fft");
        let mut cpass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("fx-fft"),
            timestamp_writes: None,
        });
        cpass.set_pipeline(&pipe.1);
        cpass.set_bind_group(0, &group, &[]);
        cpass.dispatch_workgroups(groups[0].max(1), groups[1].max(1), 1);
    }
}

fn uniforms(ctx: &GpuContext, all: &[F]) -> (wgpu::Buffer, u64) {
    use wgpu::util::DeviceExt;
    let size = std::mem::size_of::<F>();
    let align = (ctx.device.limits().min_uniform_buffer_offset_alignment as usize).max(1);
    let stride = size.div_ceil(align) * align;
    let mut bytes = vec![0u8; stride * all.len().max(1)];
    for (i, p) in all.iter().enumerate() {
        if let Some(slot) = bytes.get_mut(i * stride..i * stride + size) {
            slot.copy_from_slice(bytemuck::bytes_of(p));
        }
    }
    let buf = ctx
        .device
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("fx-fft-params"),
            contents: &bytes,
            usage: wgpu::BufferUsages::UNIFORM,
        });
    (buf, stride as u64)
}
