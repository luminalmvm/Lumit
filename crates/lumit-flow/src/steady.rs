use lumit_gpu::GpuContext;

pub struct CardPair {
    pub(crate) w: usize,
    pub(crate) h: usize,
    pub(crate) fwd: wgpu::Buffer,
    pub(crate) bwd: wgpu::Buffer,
}

impl CardPair {
    pub(crate) fn new(ctx: &GpuContext, w: usize, h: usize) -> Self {
        let field = |label| {
            ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: (w * h * 8) as u64,
                usage: wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::COPY_DST
                    | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            })
        };
        CardPair {
            w,
            h,
            fwd: field("flow-steady-fwd"),
            bwd: field("flow-steady-bwd"),
        }
    }

    #[must_use]
    pub fn bytes(&self) -> usize {
        self.w * self.h * 16
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Step {
    w: u32,
    h: u32,
    at: u32,
    up_w: u32,
    up_h: u32,
    up_at: u32,
    pad: [u32; 2],
}

const UNIFORM_STRIDE: usize = 256;

struct Scratch {
    w: usize,
    h: usize,
    steps: Vec<Step>,
    params: wgpu::Buffer,
    trust: wgpu::Buffer,
    cells: wgpu::Buffer,
}

impl Scratch {
    fn new(ctx: &GpuContext, w: usize, h: usize) -> Self {
        let (steps, cells) = steps(w, h);
        let buffer = |label, bytes: usize, usage| {
            ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: bytes.max(16) as u64,
                usage,
                mapped_at_creation: false,
            })
        };
        let params = buffer(
            "flow-steady-params",
            steps.len() * UNIFORM_STRIDE,
            wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        );
        for (i, step) in steps.iter().enumerate() {
            ctx.queue.write_buffer(
                &params,
                (i * UNIFORM_STRIDE) as u64,
                bytemuck::bytes_of(step),
            );
        }
        Scratch {
            w,
            h,
            steps,
            params,
            trust: buffer("flow-trust", w * h * 4, wgpu::BufferUsages::STORAGE),
            cells: buffer("flow-cells", cells * 16, wgpu::BufferUsages::STORAGE),
        }
    }
}

pub(crate) struct Steady {
    layout: wgpu::BindGroupLayout,
    push_first: wgpu::ComputePipeline,
    push: wgpu::ComputePipeline,
    turn: wgpu::ComputePipeline,
    pull: wgpu::ComputePipeline,
    pull_last: wgpu::ComputePipeline,
    scratch: Option<Scratch>,
}

pub(crate) fn scratch_bytes(w: usize, h: usize) -> usize {
    w * h * 4 + steps(w, h).1 * 16
}

fn steps(w: usize, h: usize) -> (Vec<Step>, usize) {
    let mut out = Vec::new();
    let (mut lw, mut lh, mut at, mut end) = (w, h, 0, 0);
    while lw > 1 || lh > 1 {
        let (uw, uh) = (lw.div_ceil(2), lh.div_ceil(2));
        out.push(Step {
            w: lw as u32,
            h: lh as u32,
            at: at as u32,
            up_w: uw as u32,
            up_h: uh as u32,
            up_at: end as u32,
            pad: [0; 2],
        });
        at = end;
        end += uw * uh;
        (lw, lh) = (uw, uh);
    }
    out.push(Step {
        w: 1,
        h: 1,
        at: at as u32,
        up_w: 1,
        up_h: 1,
        up_at: at as u32,
        pad: [0; 2],
    });
    (out, end)
}

impl Steady {
    pub(crate) fn new(ctx: &GpuContext) -> Self {
        let dev = &ctx.device;
        let shader = dev.create_shader_module(wgpu::include_wgsl!("steady.wgsl"));
        let entry = |binding: u32, ty, dynamic| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: dynamic,
                min_binding_size: None,
            },
            count: None,
        };
        let storage = |binding, read_only| {
            entry(
                binding,
                wgpu::BufferBindingType::Storage { read_only },
                false,
            )
        };
        let layout = dev.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("flow-steady"),
            entries: &[
                entry(0, wgpu::BufferBindingType::Uniform, true),
                storage(1, true),
                storage(2, true),
                storage(3, false),
                storage(4, false),
                storage(5, false),
            ],
        });
        let pipeline_layout = dev.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("flow-steady"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let make = |entry: &str| {
            dev.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&pipeline_layout),
                module: &shader,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: ctx.pipeline_cache(),
            })
        };
        Steady {
            push_first: make("push_first"),
            push: make("push"),
            turn: make("turn"),
            pull: make("pull"),
            pull_last: make("pull_last"),
            layout,
            scratch: None,
        }
    }

    pub(crate) fn let_go(&mut self) {
        self.scratch = None;
    }

    pub(crate) fn record(
        &mut self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        (w, h): (usize, usize),
        fwd: &wgpu::Buffer,
        bwd: &wgpu::Buffer,
    ) -> CardPair {
        self.scratch = self.scratch.take().filter(|s| s.w == w && s.h == h);
        let s = &*self.scratch.get_or_insert_with(|| Scratch::new(ctx, w, h));
        let pair = CardPair::new(ctx, w, h);
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("flow-steady"),
            timestamp_writes: None,
        });
        fn whole(binding: u32, buffer: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
            wgpu::BindGroupEntry {
                binding,
                resource: buffer.as_entire_binding(),
            }
        }
        for (field, other, out) in [(fwd, bwd, &pair.fwd), (bwd, fwd, &pair.bwd)] {
            let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("flow-steady"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &s.params,
                            offset: 0,
                            size: wgpu::BufferSize::new(std::mem::size_of::<Step>() as u64),
                        }),
                    },
                    whole(1, field),
                    whole(2, other),
                    whole(3, &s.trust),
                    whole(4, &s.cells),
                    whole(5, out),
                ],
            });
            let mut run = |pipeline: &wgpu::ComputePipeline, step: usize, w: u32, h: u32| {
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &bind, &[(step * UNIFORM_STRIDE) as u32]);
                pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
            };
            let top = s.steps.len() - 1;
            for (i, step) in s.steps[..top].iter().enumerate() {
                let pipeline = if i == 0 { &self.push_first } else { &self.push };
                run(pipeline, i, step.up_w, step.up_h);
            }
            run(&self.turn, top, 1, 1);
            for (i, step) in s.steps[..top].iter().enumerate().rev() {
                let pipeline = if i == 0 { &self.pull_last } else { &self.pull };
                run(pipeline, i, step.w, step.h);
            }
        }
        drop(pass);
        pair
    }
}
