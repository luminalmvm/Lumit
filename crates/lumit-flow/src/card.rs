use lumit_gpu::GpuContext;
use lumit_gpu::OwnShaders;
use wgpu::util::DeviceExt;

use crate::gpu::FlowError;
use crate::{FlowEngine, FlowSettings};

#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    w: u32,
    h: u32,
    sw: u32,
    sh: u32,
    at: u32,
    from: u32,
    ow: u32,
    oh: u32,
    sign: f32,
    still: u32,
    pad0: u32,
    pad1: u32,
}

pub(crate) struct CardPipelines {
    layout: wgpu::BindGroupLayout,
    agree: wgpu::ComputePipeline,
    soften: wgpu::ComputePipeline,
    push_first: wgpu::ComputePipeline,
    push: wgpu::ComputePipeline,
    pull_top: wgpu::ComputePipeline,
    pull: wgpu::ComputePipeline,
    pull_first: wgpu::ComputePipeline,
    out_layout: wgpu::BindGroupLayout,
    write: wgpu::ComputePipeline,
    write_both: wgpu::ComputePipeline,
    frame_layout: wgpu::BindGroupLayout,
    frame_luma: wgpu::ComputePipeline,
    unread: wgpu::Buffer,
    unseen: wgpu::TextureView,
    unwritten: [wgpu::Buffer; 3],
}

struct Step {
    pipeline: wgpu::ComputePipeline,
    bind: wgpu::BindGroup,
    over: (u32, u32),
}

pub(crate) struct CardPlan {
    size: (u32, u32),
    measured: [Vec<Step>; 2],
    settle: Vec<Step>,
    trusted: [Vec<Step>; 2],
    fields: [wgpu::Buffer; 4],
    soft: wgpu::Buffer,
    rough: wgpu::Buffer,
    lumas: [wgpu::Buffer; 2],
}

pub(crate) struct Settling {
    write: Step,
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

const READ: wgpu::BufferBindingType = wgpu::BufferBindingType::Storage { read_only: true };
const WRITE: wgpu::BufferBindingType = wgpu::BufferBindingType::Storage { read_only: false };

impl CardPipelines {
    pub(crate) fn new(ctx: &GpuContext) -> Self {
        let device = &ctx.device;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("flow-card"),
            entries: &[
                entry(0, buffer(wgpu::BufferBindingType::Uniform)),
                entry(1, buffer(READ)),
                entry(2, buffer(READ)),
                entry(3, buffer(READ)),
                entry(4, buffer(WRITE)),
                entry(5, buffer(WRITE)),
                entry(6, buffer(WRITE)),
            ],
        });
        let out_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("flow-card-out"),
            entries: &[
                entry(0, buffer(wgpu::BufferBindingType::Uniform)),
                entry(1, buffer(READ)),
                entry(2, buffer(READ)),
                entry(
                    3,
                    wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba32Float,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                ),
                entry(
                    4,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                entry(5, buffer(READ)),
            ],
        });
        let frame_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("flow-frame-luma"),
            entries: &[
                entry(0, buffer(wgpu::BufferBindingType::Uniform)),
                entry(1, buffer(READ)),
                entry(2, buffer(WRITE)),
            ],
        });
        let frames = device.own_shader(wgpu::include_wgsl!("luma_frames.wgsl"));
        let work = device.own_shader(wgpu::include_wgsl!("card.wgsl"));
        let out = device.own_shader(wgpu::include_wgsl!("card_out.wgsl"));
        let bound = |layout: &wgpu::BindGroupLayout| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("flow-card"),
                bind_group_layouts: &[layout],
                push_constant_ranges: &[],
            })
        };
        let (inner, last, first) = (bound(&layout), bound(&out_layout), bound(&frame_layout));
        let [agree, soften, push_first, push, pull_top, pull, pull_first, write, write_both, frame_luma] =
            lumit_gpu::compiling::kernels(
                ctx,
                &Default::default(),
                [
                    ("agree", &work, &inner),
                    ("soften", &work, &inner),
                    ("push_first", &work, &inner),
                    ("push", &work, &inner),
                    ("pull_top", &work, &inner),
                    ("pull", &work, &inner),
                    ("pull_first", &work, &inner),
                    ("write_field", &out, &last),
                    ("write_both", &out, &last),
                    ("frame_luma", &frames, &first),
                ],
            );
        let filler = || {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("flow-card-unused"),
                size: 16,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            })
        };
        Self {
            agree,
            soften,
            push_first,
            push,
            pull_top,
            pull,
            pull_first,
            write,
            write_both,
            frame_luma,
            layout,
            out_layout,
            frame_layout,
            unread: filler(),
            unseen: device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("flow-card-unseen"),
                    size: wgpu::Extent3d::default(),
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba32Float,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default()),
            unwritten: [filler(), filler(), filler()],
        }
    }

    pub(crate) fn spare(&self) -> &wgpu::Buffer {
        let [spare, ..] = &self.unwritten;
        spare
    }

    fn step(
        &self,
        ctx: &GpuContext,
        pipeline: &wgpu::ComputePipeline,
        params: Params,
        slots: &[(u32, &wgpu::Buffer)],
    ) -> Step {
        let uniform = uniform(ctx, params);
        let [a, b, c] = &self.unwritten;
        let spare = [&self.unread, &self.unread, &self.unread, a, b, c];
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform.as_entire_binding(),
        }];
        entries.extend((1u32..).zip(spare).map(|(binding, spare)| {
            let given = slots.iter().find(|(b, _)| *b == binding);
            wgpu::BindGroupEntry {
                binding,
                resource: given.map_or(spare, |(_, buf)| *buf).as_entire_binding(),
            }
        }));
        Step {
            pipeline: pipeline.clone(),
            bind: ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("flow-card"),
                layout: &self.layout,
                entries: &entries,
            }),
            over: (params.w, params.h),
        }
    }
}

fn uniform(ctx: &GpuContext, params: Params) -> wgpu::Buffer {
    ctx.device
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("flow-card-params"),
            contents: bytemuck::bytes_of(&params),
            usage: wgpu::BufferUsages::UNIFORM,
        })
}

fn run(pass: &mut wgpu::ComputePass<'_>, steps: &[Step]) {
    for step in steps {
        pass.set_pipeline(&step.pipeline);
        pass.set_bind_group(0, &step.bind, &[]);
        pass.dispatch_workgroups(step.over.0.div_ceil(8), step.over.1.div_ceil(8), 1);
    }
}

impl CardPlan {
    pub(crate) fn new(
        ctx: &GpuContext,
        p: &CardPipelines,
        size: (usize, usize),
        [on, back]: [&wgpu::Buffer; 2],
        [on_settled, back_settled]: [&wgpu::Buffer; 2],
        (pyramid, raw, soft): (&wgpu::Buffer, &wgpu::Buffer, &wgpu::Buffer),
        lumas: [&wgpu::Buffer; 2],
    ) -> Self {
        let (w, h) = (size.0 as u32, size.1 as u32);
        let own = Params {
            w,
            h,
            ..Params::default()
        };
        let trust = |f: &wgpu::Buffer, g: &wgpu::Buffer| {
            vec![
                p.step(ctx, &p.agree, own, &[(1, f), (2, g), (5, raw)]),
                p.step(ctx, &p.soften, own, &[(3, raw), (5, soft)]),
            ]
        };
        let mut levels = vec![(w, h, 0u32)];
        let mut end = 0;
        while let Some(&(lw, lh, _)) = levels.last().filter(|(lw, lh, _)| *lw > 1 || *lh > 1) {
            let (nw, nh) = (lw.div_ceil(2), lh.div_ceil(2));
            levels.push((nw, nh, end));
            end += nw * nh;
        }
        let between = |to: (u32, u32, u32), from: (u32, u32, u32)| Params {
            w: to.0,
            h: to.1,
            sw: from.0,
            sh: from.1,
            at: to.2,
            from: from.2,
            ..Params::default()
        };
        let mut settle = Vec::new();
        for (f, g, out) in [(on, back, on_settled), (back, on, back_settled)] {
            settle.push(p.step(ctx, &p.agree, own, &[(1, f), (2, g), (5, raw)]));
            for (n, pair) in levels.windows(2).enumerate() {
                let &[from, to] = pair else { continue };
                let params = between(to, from);
                settle.push(if n == 0 {
                    p.step(
                        ctx,
                        &p.push_first,
                        params,
                        &[(1, f), (3, raw), (4, pyramid)],
                    )
                } else {
                    p.step(ctx, &p.push, params, &[(4, pyramid)])
                });
            }
            if let Some(&top) = levels.last() {
                settle.push(p.step(ctx, &p.pull_top, between(top, top), &[(4, pyramid)]));
            }
            for (n, pair) in levels.windows(2).enumerate().rev() {
                let &[to, from] = pair else { continue };
                let params = between(to, from);
                settle.push(if n == 0 {
                    let slots = [(1, f), (3, raw), (4, pyramid), (6, out)];
                    p.step(ctx, &p.pull_first, params, &slots)
                } else {
                    p.step(ctx, &p.pull, params, &[(4, pyramid)])
                });
            }
        }
        Self {
            size: (w, h),
            measured: [trust(on, back), trust(back, on)],
            settle,
            trusted: [
                trust(on_settled, back_settled),
                trust(back_settled, on_settled),
            ],
            fields: [on, back, on_settled, back_settled].map(Clone::clone),
            soft: soft.clone(),
            rough: pyramid.clone(),
            lumas: lumas.map(Clone::clone),
        }
    }

    pub(crate) fn rough(&self) -> &wgpu::Buffer {
        &self.rough
    }

    fn write(
        &self,
        ctx: &GpuContext,
        p: &CardPipelines,
        field: usize,
        (to, sign, still): (&wgpu::Texture, f32, bool),
        guide: Option<&wgpu::Texture>,
    ) -> Option<Step> {
        let params = Params {
            w: self.size.0,
            h: self.size.1,
            ow: to.width(),
            oh: to.height(),
            sign,
            still: u32::from(still),
            ..Params::default()
        };
        let luma = self.lumas.get(field % 2)?;
        let from = [self.fields.get(field)?, &self.soft, luma];
        Some(Self::writing(ctx, p, &p.write, params, from, guide, to))
    }

    fn writing(
        ctx: &GpuContext,
        p: &CardPipelines,
        pipeline: &wgpu::ComputePipeline,
        params: Params,
        [field, second, luma]: [&wgpu::Buffer; 3],
        guide: Option<&wgpu::Texture>,
        to: &wgpu::Texture,
    ) -> Step {
        let uniform = uniform(ctx, params);
        let view = to.create_view(&wgpu::TextureViewDescriptor::default());
        let buffers = [&uniform, field, second];
        let mut entries: Vec<_> = (0u32..)
            .zip(buffers)
            .map(|(binding, b)| wgpu::BindGroupEntry {
                binding,
                resource: b.as_entire_binding(),
            })
            .collect();
        let guide = guide.map(|g| g.create_view(&wgpu::TextureViewDescriptor::default()));
        let guide = guide.as_ref().unwrap_or(&p.unseen);
        entries.extend(
            [
                wgpu::BindingResource::TextureView(&view),
                wgpu::BindingResource::TextureView(guide),
                luma.as_entire_binding(),
            ]
            .into_iter()
            .zip(3u32..)
            .map(|(resource, binding)| wgpu::BindGroupEntry { binding, resource }),
        );
        Step {
            pipeline: pipeline.clone(),
            bind: ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("flow-card-out"),
                layout: &p.out_layout,
                entries: &entries,
            }),
            over: (to.width(), to.height()),
        }
    }
}

fn pass<'e>(encoder: &'e mut wgpu::CommandEncoder, label: &str) -> wgpu::ComputePass<'e> {
    encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
        label: Some(label),
        timestamp_writes: None,
    })
}

fn same_everywhere(ctx: &GpuContext, value: [f32; 4], w: u32, h: u32) -> wgpu::Texture {
    let texels = value.repeat(w as usize * h as usize);
    lumit_gpu::fx::common::upload_flow_texels(ctx, &texels, w, h)
}

impl FlowEngine {
    #[must_use]
    pub fn on_card(&self) -> bool {
        self.gpu.is_some()
    }

    pub fn field_texture(
        &mut self,
        ctx: &GpuContext,
        a: &wgpu::Texture,
        b: &wgpu::Texture,
        set: &FlowSettings,
        turned: bool,
    ) -> Option<wgpu::Texture> {
        let made = self.gpu.as_mut()?.fields(ctx, [a, b], set, (turned, false));
        self.kept(made).map(|(on, _)| on)
    }

    pub fn fields_both_ways(
        &mut self,
        ctx: &GpuContext,
        between: [&wgpu::Texture; 2],
        set: &FlowSettings,
    ) -> Option<(wgpu::Texture, wgpu::Texture)> {
        let made = self.gpu.as_mut()?.fields(ctx, between, set, (false, true));
        let (on, back) = self.kept(made)?;
        Some((on, back?))
    }

    pub fn settled_textures(
        &mut self,
        ctx: &GpuContext,
        a: &wgpu::Texture,
        b: &wgpu::Texture,
        set: &FlowSettings,
    ) -> Option<(wgpu::Texture, wgpu::Texture)> {
        let made = self.gpu.as_mut()?.settled_textures(ctx, a, b, set);
        self.kept(made)
    }

    fn kept<T>(&mut self, made: Result<T, FlowError>) -> Option<T> {
        match made {
            Ok(made) => Some(made),
            Err(FlowError::NoRoom | FlowError::DimensionMismatch) => None,
            Err(_) => {
                self.gpu = None;
                None
            }
        }
    }
}

impl crate::gpu::GpuFlow {
    fn fields(
        &mut self,
        ctx: &GpuContext,
        [a, b]: [&wgpu::Texture; 2],
        set: &FlowSettings,
        (turned, both): (bool, bool),
    ) -> Result<(wgpu::Texture, Option<wgpu::Texture>), FlowError> {
        let (w, h) = (a.width(), a.height());
        let still = a == b;
        let Some(size) = self.plan_for(a, b, set)? else {
            let trust = if still { 1.0 } else { crate::VALID_DIM };
            let same = || same_everywhere(ctx, [0.0, 0.0, trust, 0.0], w, h);
            return Ok((same(), both.then(same)));
        };
        let field = || lumit_gpu::fx::common::flow_texture(ctx, w, h);
        let (on, back) = (field(), both.then(field));
        let sign = if turned { -1.0 } else { 1.0 };
        let lumas = self.luma_binds(a, b, size)?;
        let missing = || FlowError::Pipeline("plan missing".into());
        let (p, plan) = self.card()?;
        let mut writes = vec![plan
            .write(ctx, p, 0, (&on, sign, still), Some(a))
            .ok_or_else(missing)?];
        if let Some(back) = &back {
            let write = plan.write(ctx, p, 1, (back, sign, still), Some(b));
            writes.push(write.ok_or_else(missing)?);
        }
        let mut encoder = ctx.encoder("flow-field");
        if !still {
            self.record_luma(&mut encoder, &lumas, size);
            self.record_solve(&mut encoder);
        }
        {
            let mut pass = pass(&mut encoder, "flow-field");
            for (trust, write) in plan.measured.iter().zip(&writes) {
                if !still {
                    run(&mut pass, trust);
                }
                run(&mut pass, std::slice::from_ref(write));
            }
        }
        drop(encoder);
        ctx.flush_paced();
        Ok((on, back))
    }

    fn settled_textures(
        &mut self,
        ctx: &GpuContext,
        a: &wgpu::Texture,
        b: &wgpu::Texture,
        set: &FlowSettings,
    ) -> Result<(wgpu::Texture, wgpu::Texture), FlowError> {
        let (w, h) = set.working_size(a.width() as usize, a.height() as usize);
        let (w, h) = (w as u32, h as u32);
        let Some(size) = self.plan_for(a, b, set)? else {
            let still = || same_everywhere(ctx, [0.0, 0.0, 1.0, 0.0], w, h);
            return Ok((still(), still()));
        };
        let on = lumit_gpu::fx::common::flow_texture(ctx, w, h);
        let back = lumit_gpu::fx::common::flow_texture(ctx, w, h);
        let lumas = self.luma_binds(a, b, size)?;
        let missing = || FlowError::Pipeline("plan missing".into());
        let (p, plan) = self.card()?;
        let still = a == b;
        let on_out = plan
            .write(ctx, p, 2, (&on, 1.0, still), None)
            .ok_or_else(missing)?;
        let back_out = plan
            .write(ctx, p, 3, (&back, 1.0, still), None)
            .ok_or_else(missing)?;
        let mut encoder = ctx.encoder("flow-settled");
        if !still {
            self.record_luma(&mut encoder, &lumas, size);
            self.record_solve(&mut encoder);
        }
        {
            let mut pass = pass(&mut encoder, "flow-settled");
            let [on_trust, back_trust] = &plan.trusted;
            if !still {
                run(&mut pass, &plan.settle);
                run(&mut pass, on_trust);
            }
            run(&mut pass, &[on_out]);
            if !still {
                run(&mut pass, back_trust);
            }
            run(&mut pass, &[back_out]);
        }
        drop(encoder);
        ctx.flush_paced();
        Ok((on, back))
    }

    pub(crate) fn settling(
        &self,
        ctx: &GpuContext,
        both: &wgpu::Texture,
    ) -> Result<Settling, FlowError> {
        let (p, plan) = self.card()?;
        let params = Params {
            w: plan.size.0,
            h: plan.size.1,
            ..Params::default()
        };
        let [_, _, on, back] = &plan.fields;
        Ok(Settling {
            write: CardPlan::writing(
                ctx,
                p,
                &p.write_both,
                params,
                [on, back, &plan.lumas[0]],
                None,
                both,
            ),
        })
    }

    pub(crate) fn record_settling(&self, encoder: &mut wgpu::CommandEncoder, settling: Settling) {
        if let Ok((_, plan)) = self.card() {
            let mut pass = pass(encoder, "flow-settled");
            run(&mut pass, &plan.settle);
            run(&mut pass, &[settling.write]);
        }
    }

    pub(crate) fn frame_lumas(
        &self,
        frames: &[wgpu::Buffer; 2],
        size: (usize, usize),
        at: (usize, usize),
        words: u32,
    ) -> Result<[wgpu::BindGroup; 2], FlowError> {
        let (p, _) = self.card()?;
        let lumas = self.first_lumas()?;
        let numbers = [
            at.0 as u32,
            at.1 as u32,
            size.0 as u32,
            size.1 as u32,
            (size.0 / at.0.max(1)).max(1) as u32,
            words,
            0,
            0,
        ];
        let device = &self.ctx.device;
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("flow-frame-luma-params"),
            contents: bytemuck::bytes_of(&numbers),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bind = |from: &wgpu::Buffer, to: &wgpu::Buffer| {
            let entries: Vec<_> = (0u32..)
                .zip([&uniform, from, to])
                .map(|(binding, b)| wgpu::BindGroupEntry {
                    binding,
                    resource: b.as_entire_binding(),
                })
                .collect();
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("flow-frame-luma"),
                layout: &p.frame_layout,
                entries: &entries,
            })
        };
        let ([a, b], [to_a, to_b]) = (frames, lumas);
        Ok([bind(a, to_a), bind(b, to_b)])
    }

    pub(crate) fn record_frame_lumas(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        lumas: &[wgpu::BindGroup; 2],
        at: (usize, usize),
    ) {
        let Ok((p, _)) = self.card() else {
            return;
        };
        let mut pass = pass(encoder, "flow-frame-luma");
        pass.set_pipeline(&p.frame_luma);
        for bind in lumas {
            pass.set_bind_group(0, bind, &[]);
            pass.dispatch_workgroups(at.0.div_ceil(8) as u32, at.1.div_ceil(8) as u32, 1);
        }
    }
}
