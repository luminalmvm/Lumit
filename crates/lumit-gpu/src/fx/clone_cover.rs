use crate::own_shader::OwnShaders as _;
use wgpu::util::DeviceExt;

use super::lens_blur::{bind_layout, Slot};
use super::{work_texture, FxEngine};
use crate::pipeline_cache::DevicePipelines as _;
use crate::GpuContext;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloneEdge {
    None = 0,
    Picture = 1,
    Cover = 2,
}
#[derive(Debug, Clone, Copy)]
pub struct CloneCover<'a> {
    pub top: u32,
    pub rows: u32,
    pub opacity: f32,
    pub starts: &'a [u32],
    pub runs: &'a [[f32; 2]],
}

#[derive(Debug, Clone)]
pub struct CloneDeformOp<'a> {
    pub shift: [f32; 2],
    pub other: Option<&'a wgpu::Texture>,
    pub operation: u32,
    pub edge: CloneEdge,
    pub copies: &'a [CloneCover<'a>],
    pub cut: CloneEdge,
    pub cut_by: Option<CloneCover<'a>>,
    pub mix: f32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Shape {
    size: [i32; 2],
    other_at: [i32; 2],
    shift: [f32; 2],
    operation: u32,
    edge: u32,
    cut: u32,
    copies: u32,
    mix: f32,
    spare: u32,
}

pub(super) struct Kernel {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::ComputePipeline,
    working: wgpu::TextureFormat,
}

impl Kernel {
    pub(super) fn new(ctx: &GpuContext) -> Self {
        let working = ctx.working();
        let label = "fx-clone-cover";
        let layout = bind_layout(
            &ctx.device,
            label,
            &[
                (0, Slot::Uniform),
                (1, Slot::Tex),
                (2, Slot::Tex),
                (3, Slot::Spans),
                (4, Slot::Spans),
                (5, Slot::Spans),
                (6, Slot::Store(working)),
            ],
            wgpu::ShaderStages::COMPUTE,
        );
        let module = ctx.device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some(label),
            source: wgpu::ShaderSource::Wgsl(
                super::at_depth(working, include_str!("../fx_clone_cover.wgsl")).into(),
            ),
        });
        let pipeline_layout = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[&layout],
                push_constant_ranges: &[],
            });
        let pipeline = ctx
            .device
            .cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some("main"),
                compilation_options: Default::default(),
                cache: None,
            });
        Self {
            layout,
            pipeline,
            working,
        }
    }
}

impl FxEngine {
    pub fn clone_deform(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        op: &CloneDeformOp<'_>,
    ) -> wgpu::Texture {
        let kernel = self
            .take_kept::<Kernel>()
            .filter(|kernel| kernel.working == ctx.working())
            .unwrap_or_else(|| Box::new(Kernel::new(ctx)));
        let buffer = |label, contents: &[u8], usage| {
            ctx.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(label),
                    contents,
                    usage,
                })
        };
        let other = op.other.unwrap_or(src);
        let centred = |outer: u32, inner: u32| ((i64::from(outer) - i64::from(inner)) / 2) as i32;
        let shape = buffer(
            "fx-clone-cover-shape",
            bytemuck::bytes_of(&Shape {
                size: [w as i32, h as i32],
                other_at: [centred(w, other.width()), centred(h, other.height())],
                shift: op.shift,
                operation: op.other.map_or(0, |_| op.operation + 1),
                edge: op.edge as u32,
                cut: op.cut as u32,
                copies: op.copies.len() as u32,
                mix: op.mix,
                spare: 0,
            }),
            wgpu::BufferUsages::UNIFORM,
        );
        let mut covers: Vec<[u32; 4]> = Vec::new();
        let mut starts: Vec<u32> = Vec::new();
        let mut runs: Vec<[f32; 2]> = Vec::new();
        for cover in op.copies.iter().chain(&op.cut_by) {
            let (line, run) = (starts.len() as u32, runs.len() as u32);
            let across = cover
                .runs
                .iter()
                .fold([f32::MAX, 0.0], |[left, right], run| {
                    [run[0].min(left), run[1].max(right)]
                });
            covers.push([
                cover.top | cover.rows << 16,
                line,
                across[0] as u32 & 0xffff | (across[1].ceil() as u32) << 16,
                cover.opacity.to_bits(),
            ]);
            starts.extend(cover.starts.iter().map(|start| run + start));
            runs.extend_from_slice(cover.runs);
        }
        covers.push([0; 4]);
        starts.push(0);
        runs.push([0.0; 2]);
        let list = |label, contents: &[u8]| buffer(label, contents, wgpu::BufferUsages::STORAGE);
        let covers = list("fx-clone-cover-covers", bytemuck::cast_slice(&covers));
        let starts = list("fx-clone-cover-starts", bytemuck::cast_slice(&starts));
        let runs = list("fx-clone-cover-runs", bytemuck::cast_slice(&runs));
        let out = work_texture(ctx, w, h, "fx-clone-cover");
        ctx.fills(&out, w, h, &[]);
        let view = |t: &wgpu::Texture| t.create_view(&Default::default());
        let (from, by, to) = (view(src), view(other), view(&out));
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-clone-cover"),
            layout: &kernel.layout,
            entries: &[
                entry(0, shape.as_entire_binding()),
                entry(1, wgpu::BindingResource::TextureView(&from)),
                entry(2, wgpu::BindingResource::TextureView(&by)),
                entry(3, covers.as_entire_binding()),
                entry(4, starts.as_entire_binding()),
                entry(5, runs.as_entire_binding()),
                entry(6, wgpu::BindingResource::TextureView(&to)),
            ],
        });
        {
            let mut encoder = ctx.encoder("fx-clone-cover");
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("fx-clone-cover"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&kernel.pipeline);
            pass.set_bind_group(0, &bind, &[]);
            pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
        }
        self.keep(kernel);
        out
    }
}
