use crate::own_shader::OwnShaders as _;
use super::{bind, entry, LightSum, DEPTH_VIEW, MOTION_VIEW, READ, UNIFORM};
use crate::compiling::Compiling;
use crate::{GpuContext};

const HALF: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const MOST_LEVELS: u32 = 9;
const WIDEST: f32 = 5.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glow {
    pub amount: f32,
    pub spread: f32,
    pub white: f32,
    pub px: f32,
}

impl Glow {
    pub const NONE: Glow = Glow {
        amount: 0.0,
        spread: 1.0,
        white: 0.0,
        px: 1.0,
    };

    fn shares(&self, levels: u32) -> Vec<f32> {
        let first = self.px.max(1e-3).log2();
        let all: f32 = (0..=WIDEST as u32)
            .map(|k| self.spread.powi(k as i32))
            .sum();
        let weight = |k: f32| {
            let inside = (k + 1.0).clamp(0.0, 1.0) * (WIDEST + 1.0 - k).clamp(0.0, 1.0);
            inside * self.spread.powf(k.max(0.0)) / all.max(1e-6)
        };
        (0..levels)
            .map(|level| {
                let k = level as f32 - first;
                let finer = if level == 0 { WIDEST as u32 + 1 } else { 0 };
                (0..=finer).map(|d| weight(k - d as f32)).sum()
            })
            .collect()
    }

    fn levels(&self, w: u32, h: u32) -> u32 {
        let wanted = (self.px.max(1e-3).log2() + WIDEST + 1.0).ceil().max(1.0) as u32;
        let room = w.min(h).max(2).ilog2();
        wanted.min(room).clamp(2, MOST_LEVELS)
    }

    pub(super) fn shows(&self, depth: [f32; 4]) -> bool {
        let views = (DEPTH_VIEW + MOTION_VIEW) as u32;
        self.amount > 0.0 && (depth[2] as u32 & views) == 0
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Step {
    share: f32,
    keep: f32,
    pad: [f32; 2],
}

type Pass = (wgpu::BindGroupLayout, wgpu::ComputePipeline);
type Coming = (wgpu::BindGroupLayout, Compiling<wgpu::ComputePipeline>);

pub(super) struct GlowPipes {
    pub(super) finish: Pass,
    pub(super) smooth: wgpu::Sampler,
    lift: Pass,
    down: Pass,
    up: Pass,
}

const SMOOTH: wgpu::BindingType = wgpu::BindingType::Texture {
    sample_type: wgpu::TextureSampleType::Float { filterable: true },
    view_dimension: wgpu::TextureViewDimension::D2,
    multisampled: false,
};

const FILTER: wgpu::BindingType = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);

const LIFTED: wgpu::BindingType = wgpu::BindingType::StorageTexture {
    access: wgpu::StorageTextureAccess::WriteOnly,
    format: HALF,
    view_dimension: wgpu::TextureViewDimension::D2,
};

pub(super) struct Starting {
    finish: Coming,
    lift: Coming,
    down: Coming,
    up: Coming,
    smooth: wgpu::Sampler,
}

impl Starting {
    pub(super) fn new(
        device: &wgpu::Device,
        draw: &wgpu::ShaderModule,
        resolve: &[wgpu::BindGroupLayoutEntry],
    ) -> Self {
        let module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("fx-phys-glow"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../../fx_phys_glow.wgsl").into()),
        });
        let make = |module, name: &'static str, entries: &[wgpu::BindGroupLayoutEntry]| {
            let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(name),
                entries,
            });
            let pipe = crate::fx::phys_pipes::compile(device, module, &[&layout], name);
            (layout, pipe)
        };
        let finish = [resolve, &[entry(23, SMOOTH), entry(24, FILTER)]].concat();
        Self {
            finish: make(draw, "phys_resolve_glow", &finish),
            lift: make(
                draw,
                "phys_lift",
                &[entry(10, UNIFORM), entry(20, READ), entry(25, LIFTED)],
            ),
            down: make(
                &module,
                "glow_down",
                &[entry(0, SMOOTH), entry(1, FILTER), entry(2, LIFTED)],
            ),
            up: make(
                &module,
                "glow_up",
                &[
                    entry(0, SMOOTH),
                    entry(1, FILTER),
                    entry(2, LIFTED),
                    entry(3, SMOOTH),
                    entry(4, UNIFORM),
                ],
            ),
            smooth: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("fx-phys-glow"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
        }
    }

    pub(super) fn wait(self) -> GlowPipes {
        GlowPipes {
            finish: (self.finish.0, self.finish.1.wait()),
            lift: (self.lift.0, self.lift.1.wait()),
            down: (self.down.0, self.down.1.wait()),
            up: (self.up.0, self.up.1.wait()),
            smooth: self.smooth,
        }
    }
}

impl GlowPipes {
    pub(super) fn lit(
        &self,
        ctx: &GpuContext,
        sum: &LightSum,
        view: &wgpu::Buffer,
        glow: &Glow,
    ) -> wgpu::Texture {
        let lifted = Self::picture(ctx, sum.w, sum.h);
        let to = lifted.create_view(&Default::default());
        let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-phys-lift"),
            layout: &self.lift.0,
            entries: &[
                bind(10, view.as_entire_binding()),
                bind(20, sum.light().as_entire_binding()),
                bind(25, wgpu::BindingResource::TextureView(&to)),
            ],
        });
        let mut enc = ctx.encoder("fx-phys-lift");
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("fx-phys-lift"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.lift.1);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(sum.w.div_ceil(8), sum.h.div_ceil(8), 1);
        drop(pass);
        drop(enc);
        let wide = self.spread(ctx, &lifted, glow);
        ctx.recycle(lifted);
        wide
    }

    fn picture(ctx: &GpuContext, w: u32, h: u32) -> wgpu::Texture {
        crate::fx::work_texture_as(ctx, w, h, HALF, "fx-phys-glow")
    }

    fn run(
        &self,
        ctx: &GpuContext,
        (layout, pipe): &Pass,
        from: &wgpu::Texture,
        wide: Option<(&wgpu::Texture, Step)>,
        out: &wgpu::Texture,
    ) {
        use wgpu::util::DeviceExt;
        use wgpu::BindingResource::{Sampler, TextureView};
        let [from, to] = [from, out].map(|t| t.create_view(&Default::default()));
        let wide = wide.map(|(t, step)| {
            let params = ctx
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("fx-phys-glow"),
                    contents: bytemuck::bytes_of(&step),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
            (t.create_view(&Default::default()), params)
        });
        let mut entries = vec![
            bind(0, TextureView(&from)),
            bind(1, Sampler(&self.smooth)),
            bind(2, TextureView(&to)),
        ];
        if let Some((view, params)) = &wide {
            entries.push(bind(3, TextureView(view)));
            entries.push(bind(4, params.as_entire_binding()));
        }
        let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-phys-glow"),
            layout,
            entries: &entries,
        });
        let mut enc = ctx.encoder("fx-phys-glow");
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("fx-phys-glow"),
            timestamp_writes: None,
        });
        pass.set_pipeline(pipe);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(out.width().div_ceil(8), out.height().div_ceil(8), 1);
    }

    fn spread(&self, ctx: &GpuContext, lifted: &wgpu::Texture, glow: &Glow) -> wgpu::Texture {
        let (w, h) = (lifted.width(), lifted.height());
        let levels = glow.levels(w, h);
        let shares = glow.shares(levels);
        let mut finer: Vec<wgpu::Texture> = Vec::with_capacity(levels as usize);
        for level in 1..=levels {
            let next = Self::picture(ctx, (w >> level).max(1), (h >> level).max(1));
            self.run(ctx, &self.down, finer.last().unwrap_or(lifted), None, &next);
            finer.push(next);
        }
        let mut wide = None;
        let mut keep = shares.last().copied().unwrap_or(0.0);
        while let Some(own) = finer.pop() {
            let Some(under) = wide.take() else {
                wide = Some(own);
                continue;
            };
            let out = Self::picture(ctx, own.width(), own.height());
            let share = shares.get(finer.len()).copied().unwrap_or(0.0);
            let step = Step {
                share,
                keep,
                pad: [0.0; 2],
            };
            self.run(ctx, &self.up, &own, Some((&under, step)), &out);
            ctx.recycle(own);
            ctx.recycle(under);
            wide = Some(out);
            keep = 1.0;
        }
        wide.unwrap_or_else(|| Self::picture(ctx, 1, 1))
    }
}
