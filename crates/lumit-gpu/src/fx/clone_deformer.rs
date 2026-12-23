use crate::GpuContext;
use wgpu::util::DeviceExt;

use super::work_texture;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Deform {
    Align {
        sides: [u32; 2],
        to: [f32; 2],
        shift: Option<[f32; 2]>,
    },
    Boolean {
        operation: u32,
    },
    Round {
        radius: f32,
    },
}

pub struct CloneDeformerOp<'a> {
    pub deform: Deform,
    pub vector: bool,
    pub mix: f32,
    pub other: Option<&'a wgpu::Texture>,
    pub edge: Option<&'a wgpu::Buffer>,
    pub finished: bool,
    pub other_edge: Option<&'a wgpu::Buffer>,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    size: [u32; 2],
    flags: u32,
    operation: u32,
    align: [u32; 2],
    to: [f32; 2],
    shift: [f32; 2],
    other_at: [i32; 2],
    radius: f32,
    mix: f32,
    other_size: [u32; 2],
}

const EDGE: u32 = 1;
const EDGE_GIVEN: u32 = 2;
const EDGE_FINISHED: u32 = 4;
const OTHER: u32 = 8;
const OTHER_EDGE: u32 = 16;
const ALIGN: u32 = 32;
const SHIFT_GIVEN: u32 = 64;
const ROUND: u32 = 128;

const PASSES: [&str; 13] = [
    "measure",
    "seeds",
    "columns",
    "rows",
    "near_columns",
    "near_rows",
    "disc_columns",
    "disc_rows",
    "runs",
    "merge",
    "gather",
    "centres",
    "finish",
];

const SEARCHED: f32 = 256.0;

const KEPT_EDGES: usize = 4;

struct Edge {
    key: Vec<u32>,
    buffer: wgpu::Buffer,
}

pub struct CloneDeformerKernels {
    layout: wgpu::BindGroupLayout,
    pipes: Vec<(&'static str, wgpu::ComputePipeline)>,
    working: wgpu::TextureFormat,
    edges: Vec<Edge>,
    scratch: Option<(u64, [wgpu::Buffer; 4])>,
    empty: wgpu::Buffer,
    held: Option<lumit_budget::Reservation>,
}

impl CloneDeformerKernels {
    #[must_use]
    pub fn new(ctx: &GpuContext) -> Self {
        let device = &ctx.device;
        let label = "fx-clone-deformer";
        let module = ctx.effect_shader(label, include_str!("../fx_clone_deformer.wgsl"));
        let entry = |binding: u32, ty: wgpu::BindingType| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty,
            count: None,
        };
        let buffer = |ty: wgpu::BufferBindingType| wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let texture = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let mut entries = vec![
            entry(0, buffer(wgpu::BufferBindingType::Uniform)),
            entry(1, texture),
            entry(2, texture),
        ];
        for binding in 3..10 {
            let read_only = binding < 5;
            entries.push(entry(
                binding,
                buffer(wgpu::BufferBindingType::Storage { read_only }),
            ));
        }
        entries.push(entry(
            10,
            wgpu::BindingType::StorageTexture {
                access: wgpu::StorageTextureAccess::WriteOnly,
                format: ctx.working(),
                view_dimension: wgpu::TextureViewDimension::D2,
            },
        ));
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(label),
            entries: &entries,
        });
        let pipeline_layout = ctx.effect_layout(label, &[&layout]);
        let pipes = PASSES
            .iter()
            .map(|entry| {
                let pipe = ctx.compute_pipeline(label, Some(&pipeline_layout), &module, entry);
                (*entry, pipe)
            })
            .collect();
        Self {
            layout,
            pipes,
            working: ctx.working(),
            edges: Vec::new(),
            scratch: None,
            empty: storage(ctx, 16),
            held: None,
        }
    }

    #[must_use]
    pub fn working(&self) -> wgpu::TextureFormat {
        self.working
    }

    #[must_use]
    pub fn fits(ctx: &GpuContext, w: u32, h: u32) -> bool {
        let limits = ctx.device.limits();
        let most = u64::from(limits.max_storage_buffer_binding_size).min(limits.max_buffer_size);
        limits.max_storage_buffers_per_shader_stage >= 7 && u64::from(w) * u64::from(h) * 4 <= most
    }

    pub fn edge(
        &mut self,
        ctx: &GpuContext,
        key: Vec<u32>,
        make: impl FnOnce() -> Vec<f32>,
    ) -> wgpu::Buffer {
        if let Some(at) = self.edges.iter().position(|e| e.key == key) {
            let edge = self.edges.remove(at);
            let buffer = edge.buffer.clone();
            self.edges.insert(0, edge);
            return buffer;
        }
        let buffer = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-clone-deformer-edge"),
                contents: bytemuck::cast_slice(&make()),
                usage: wgpu::BufferUsages::STORAGE,
            });
        let kept = buffer.clone();
        self.edges.insert(0, Edge { key, buffer: kept });
        self.edges.truncate(KEPT_EDGES);
        buffer
    }

    pub fn run(
        &mut self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        op: &CloneDeformerOp<'_>,
    ) -> wgpu::Texture {
        let mut u: Params = bytemuck::Zeroable::zeroed();
        u.size = [w, h];
        u.mix = op.mix;
        let on = |yes: bool, flag: u32| if yes { flag } else { 0 };
        u.flags = on(op.vector, EDGE)
            | on(op.edge.is_some(), EDGE_GIVEN)
            | on(op.finished, EDGE_FINISHED)
            | on(op.other_edge.is_some(), OTHER_EDGE);
        let mut passes: Vec<(&str, [u32; 2])> = Vec::new();
        let tiles = |side: u32| [w.div_ceil(side), h.div_ceil(side)];
        let lines = [
            ("columns", [w.div_ceil(64), 1]),
            ("rows", [h.div_ceil(64), 1]),
        ];
        let near = [
            ("near_columns", [w.div_ceil(32), h.div_ceil(2)]),
            ("near_rows", tiles(8)),
        ];
        let disc = [("disc_columns", tiles(8)), ("disc_rows", tiles(8))];
        match op.deform {
            Deform::Align { sides, to, shift } => {
                u.flags |= ALIGN | on(shift.is_some(), SHIFT_GIVEN);
                (u.align, u.to, u.shift) = (sides, to, shift.unwrap_or_default());
                if shift.is_none() {
                    passes.push(("measure", tiles(16)));
                }
            }
            Deform::Boolean { operation } => {
                u.operation = operation;
                if let Some(other) = op.other {
                    let (ow, oh) = (other.width(), other.height());
                    let middle =
                        |own: u32, other: u32| ((i64::from(own) - i64::from(other)) / 2) as i32;
                    u.flags |= OTHER;
                    u.other_at = [middle(w, ow), middle(h, oh)];
                    u.other_size = [ow, oh];
                }
            }
            Deform::Round { radius } => {
                u.radius = radius;
                if !op.finished {
                    u.flags |= ROUND;
                    if radius > 0.5 {
                        passes.push(("seeds", [w.div_ceil(2), h.div_ceil(32)]));
                        passes.extend(if radius <= SEARCHED { near } else { lines });
                        passes.push(("runs", [w.div_ceil(64), h]));
                        passes.push(("merge", tiles(8)));
                        passes.push(("gather", tiles(8)));
                        passes.push(("centres", tiles(8)));
                        passes.extend(if radius <= SEARCHED { disc } else { lines });
                    }
                }
            }
        }
        let wide = passes.len() > 1;
        passes.push(("finish", tiles(8)));

        let device = &ctx.device;
        let ubuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("fx-clone-deformer-params"),
            contents: bytemuck::bytes_of(&u),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bounds = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("fx-clone-deformer-bounds"),
            contents: bytemuck::cast_slice(&[u32::MAX, u32::MAX, 0, 0]),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let spare: [wgpu::Buffer; 4] = std::array::from_fn(|_| storage(ctx, 16));
        let scratch = if wide {
            self.scratch(ctx, u64::from(w) * u64::from(h) * 4)
        } else {
            spare
        };
        let out = work_texture(ctx, w, h, "fx-clone-deformer-out");
        let views =
            [src, op.other.unwrap_or(src), &out].map(|t| t.create_view(&Default::default()));
        let picture = |view| wgpu::BindingResource::TextureView(view);
        let resources = [
            ubuf.as_entire_binding(),
            picture(&views[0]),
            picture(&views[1]),
            op.edge.unwrap_or(&self.empty).as_entire_binding(),
            op.other_edge.unwrap_or(&self.empty).as_entire_binding(),
            scratch[0].as_entire_binding(),
            scratch[1].as_entire_binding(),
            scratch[2].as_entire_binding(),
            scratch[3].as_entire_binding(),
            bounds.as_entire_binding(),
            picture(&views[2]),
        ];
        let entries: Vec<wgpu::BindGroupEntry<'_>> = resources
            .into_iter()
            .zip(0..)
            .map(|(resource, binding)| wgpu::BindGroupEntry { binding, resource })
            .collect();
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-clone-deformer-bind"),
            layout: &self.layout,
            entries: &entries,
        });
        let mut enc = ctx.encoder("fx-clone-deformer");
        for (name, [across, down]) in passes {
            let Some((_, pipe)) = self.pipes.iter().find(|(e, _)| *e == name) else {
                continue;
            };
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some(name),
                timestamp_writes: None,
            });
            pass.set_pipeline(pipe);
            pass.set_bind_group(0, &bind, &[]);
            pass.dispatch_workgroups(across, down, 1);
        }
        drop(enc);
        self.settle(ctx);
        out
    }

    fn scratch(&mut self, ctx: &GpuContext, bytes: u64) -> [wgpu::Buffer; 4] {
        match &self.scratch {
            Some((held, buffers)) if *held == bytes => buffers.clone(),
            _ => {
                let made: [wgpu::Buffer; 4] = std::array::from_fn(|_| storage(ctx, bytes));
                ctx.charge_vram(bytes * 4);
                self.scratch = Some((bytes, made.clone()));
                made
            }
        }
    }

    fn settle(&mut self, ctx: &GpuContext) {
        let edges: u64 = self.edges.iter().map(|e| e.buffer.size()).sum();
        let bytes = edges + self.scratch.as_ref().map_or(0, |(bytes, _)| bytes * 4);
        self.held = None;
        let ledger = ctx.ledger();
        if !ledger.pressure(lumit_budget::Tier::Vram).should_trim() {
            self.held = ledger.try_reserve(lumit_budget::Tier::Vram, bytes);
        }
        if self.held.is_none() {
            self.edges.clear();
            self.scratch = None;
        }
    }

    pub fn let_go(fx: &super::FxEngine) {
        if let Some(mut kernels) = fx.take_kept::<Self>() {
            kernels.edges.clear();
            kernels.scratch = None;
            kernels.held = None;
            fx.keep(kernels);
        }
    }
}

fn storage(ctx: &GpuContext, bytes: u64) -> wgpu::Buffer {
    ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("fx-clone-deformer-scratch"),
        size: bytes,
        usage: wgpu::BufferUsages::STORAGE,
        mapped_at_creation: false,
    })
}
