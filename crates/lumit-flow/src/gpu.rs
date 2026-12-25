//! The WGSL DIS backend (docs/impl/optical-flow.md §1) — the fast path.
//!
//! In plain terms: the same patch-search algorithm as the CPU oracle in
//! `lib.rs`, but run as GPU compute shaders — thousands of patches solved at
//! once instead of one after another. The shader mirrors the CPU code
//! operation for operation (same loop orders, same constants), which is what
//! lets the tests demand the two agree within float noise. Flow fields live
//! in plain f32 storage buffers rather than fp16 textures for the same
//! reason: fp16 rounding would eat the 1e-3 parity budget (§6.5).
//!
//! Failure is always an `Err`, never a fault: callers (`FlowEngine`) degrade
//! to the CPU path.

use lumit_gpu::pipeline_cache::DevicePipelines as _;
use crate::{patch_count, FlowField, Gray, PATCH};
use lumit_gpu::GpuContext;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum FlowError {
    #[error("flow pipeline creation failed: {0}")]
    Pipeline(String),
    #[error("flow readback failed: {0}")]
    Readback(String),
    #[error("frame dimensions differ")]
    DimensionMismatch,
    #[error("no room for the flow solver while an export runs")]
    NoRoom,
}

/// One uniform block per pyramid level (matches `Params` in dis.wgsl).
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    w: u32,
    h: u32,
    pw: u32,
    ph: u32,
    cw: u32,
    ch: u32,
    npx: u32,
    npy: u32,
    iters: u32,
    flow_sigma2: f32,
    pad0: u32,
    pad1: u32,
}

/// One RGBA-texture-to-luma conversion (matches `LumaParams` in luma.wgsl).
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct LumaParams {
    w: u32,
    h: u32,
    sw: u32,
    sh: u32,
    d: u32,
    pad0: u32,
    pad1: u32,
    pad2: u32,
}

struct Pipelines {
    downsample: wgpu::ComputePipeline,
    sobel: wgpu::ComputePipeline,
    upsample_init: wgpu::ComputePipeline,
    inverse_search: wgpu::ComputePipeline,
    densify: wgpu::ComputePipeline,
    smooth: wgpu::ComputePipeline,
    vr_warp: wgpu::ComputePipeline,
    vr_rewarp: wgpu::ComputePipeline,
    vr_deriv: wgpu::ComputePipeline,
    vr_sor: wgpu::ComputePipeline,
    vr_sor_rest: wgpu::ComputePipeline,
    vr_pick: wgpu::ComputePipeline,
    vr_finish: wgpu::ComputePipeline,
}

/// Per-level GPU resources (both directions share lumas and gradients).
struct Level {
    w: usize,
    h: usize,
    npx: usize,
    npy: usize,
    luma_a: wgpu::Buffer,
    luma_b: wgpu::Buffer,
    grad_a: wgpu::Buffer,
    grad_b: wgpu::Buffer,
    dense_ab: wgpu::Buffer,
    dense_ba: wgpu::Buffer,
    params: wgpu::Buffer,
}

/// One level's prebuilt bind groups for one direction, coarse → fine order.
struct LevelBinds {
    upsample: Option<wgpu::BindGroup>,
    search: wgpu::BindGroup,
    densify: wgpu::BindGroup,
    smooth: wgpu::BindGroup,
    vr_warp: wgpu::BindGroup,
    vr_deriv: wgpu::BindGroup,
    vr_sor: wgpu::BindGroup,
    vr_sor_rest: wgpu::BindGroup,
    vr_pick: Option<wgpu::BindGroup>,
    vr_finish: wgpu::BindGroup,
    w: usize,
    h: usize,
    npx: usize,
    npy: usize,
    /// Fixed-point iterations at this level: `refine_iters × (levels − lvl)`,
    /// so finer levels get more, exactly as the oracle does.
    vr_outer: usize,
}

/// Everything prebuilt for one resolution; rebuilt when the size changes.
/// Bind groups live here too — building them per call costs real time at
/// ~70 groups per flow pair.
struct Plan {
    w: usize,
    h: usize,
    /// The settings this plan was built for. A change to any of them reshapes
    /// the pyramid or the uniforms, so the plan is rebuilt rather than reused.
    set: crate::FlowSettings,
    levels: Vec<Level>,
    /// Init-field scratch, shared across levels and directions (sized for
    /// L0; cleared per direction for the coarsest level). The other scratch
    /// buffers — densified-field and patch results — are owned by the bind
    /// groups alone.
    init: wgpu::Buffer,
    staging: Option<(wgpu::Buffer, Option<lumit_budget::Reservation>)>,
    card: crate::card::CardPlan,
    _held: Option<lumit_budget::Reservation>,
    /// (bind group, w, h) per downsample dispatch, then per Sobel dispatch.
    pyramid_binds: Vec<(wgpu::BindGroup, usize, usize)>,
    grad_binds: Vec<(wgpu::BindGroup, usize, usize)>,
    /// Per direction (A→B then B→A), per level coarse → fine.
    dir_binds: Vec<Vec<LevelBinds>>,
}

const SOR_TILE: usize = 22;
const _: () = assert!(crate::VR_SOR == 5);

/// The GPU flow solver. Holds its own clones of the device handles (wgpu
/// handles are reference-counted; this shares the one device).
pub struct GpuFlow {
    pub(crate) ctx: GpuContext,
    layout: wgpu::BindGroupLayout,
    pipelines: Pipelines,
    card: crate::card::CardPipelines,
    /// Fillers for unused bindings (the layout is shared by all kernels).
    /// Read-only and read-write slots need distinct buffers — a read-write
    /// storage use is exclusive within a dispatch.
    dummy_ro: wgpu::Buffer,
    dummy_rw: wgpu::Buffer,
    /// The texture entry point (docs/08 §3.2): its own layout, because a
    /// texture binding is not a buffer binding and the solver's shared layout
    /// is all buffers.
    luma_layout: wgpu::BindGroupLayout,
    luma: wgpu::ComputePipeline,
    plan: Option<Plan>,
    pub(crate) stop: Option<fn() -> bool>,
    pub(crate) may_yield: bool,
}

fn storage_entry(binding: u32, read_only: bool) -> wgpu::BindGroupLayoutEntry {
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

impl GpuFlow {
    /// Build the pipelines on an existing device. Validation problems come
    /// back as `Err`, never a fault.
    pub fn new(ctx: &GpuContext) -> Result<Self, FlowError> {
        // Its answer is read back in place, which the browser build can't
        // wait for, so there the processor does this.
        lumit_gpu::device::wait_here().map_err(|e| FlowError::Readback(e.to_string()))?;
        let ctx = ctx.clone_handle();
        ctx.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let shader = ctx
            .device
            .create_shader_module(wgpu::include_wgsl!("dis.wgsl"));
        let layout = ctx
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("dis-flow"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    storage_entry(1, true),
                    storage_entry(2, true),
                    storage_entry(3, true),
                    storage_entry(4, true),
                    storage_entry(5, true),
                    storage_entry(6, false),
                    storage_entry(7, false),
                ],
            });
        let pipeline_layout = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("dis-flow"),
                bind_group_layouts: &[&layout],
                push_constant_ranges: &[],
            });
        let make = |entry: &str| {
            ctx.device
                .cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(entry),
                    layout: Some(&pipeline_layout),
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: wgpu::PipelineCompilationOptions {
                        zero_initialize_workgroup_memory: false,
                        ..Default::default()
                    },
                    cache: None,
                })
        };
        let pipelines = Pipelines {
            downsample: make("downsample"),
            sobel: make("sobel"),
            upsample_init: make("upsample_init"),
            inverse_search: make("inverse_search"),
            densify: make("densify"),
            smooth: make("smooth_flow"),
            vr_warp: make("vr_warp"),
            vr_rewarp: make("vr_rewarp"),
            vr_deriv: make("vr_deriv"),
            vr_sor: make("vr_sor"),
            vr_sor_rest: make("vr_sor_rest"),
            vr_pick: make("vr_pick"),
            vr_finish: make("vr_finish"),
        };
        let mk_dummy = |label: &str| {
            ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: 16,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            })
        };
        let dummy_ro = mk_dummy("dis-dummy-ro");
        let dummy_rw = mk_dummy("dis-dummy-rw");
        let luma_shader = ctx
            .device
            .create_shader_module(wgpu::include_wgsl!("luma.wgsl"));
        let luma_layout = ctx
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("dis-luma"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Texture {
                            // `textureLoad` only, and non-filterable accepts
                            // every float format a caller might hand over.
                            sample_type: wgpu::TextureSampleType::Float { filterable: false },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    storage_entry(2, false),
                ],
            });
        let luma =
            ctx.device
                .cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some("dis-luma"),
                    layout: Some(&ctx.device.create_pipeline_layout(
                        &wgpu::PipelineLayoutDescriptor {
                            label: Some("dis-luma"),
                            bind_group_layouts: &[&luma_layout],
                            push_constant_ranges: &[],
                        },
                    )),
                    module: &luma_shader,
                    entry_point: Some("to_luma"),
                    compilation_options: Default::default(),
                    cache: None,
                });
        let card = crate::card::CardPipelines::new(&ctx);
        if let Some(e) = pollster::block_on(ctx.device.pop_error_scope()) {
            return Err(FlowError::Pipeline(e.to_string()));
        }
        Ok(GpuFlow {
            ctx,
            layout,
            pipelines,
            card,
            dummy_ro,
            dummy_rw,
            luma_layout,
            luma,
            plan: None,
            stop: None,
            may_yield: false,
        })
    }

    /// Both flow directions for a luma pair (A→B, B→A), matching the CPU
    /// `flow_pair` bit-closely. Degenerate sizes return the same zeroed
    /// fields the CPU does.
    pub fn flow_pair(&mut self, a: &Gray, b: &Gray) -> Result<(FlowField, FlowField), FlowError> {
        self.flow_pair_with(a, b, &crate::FlowSettings::default())
    }

    /// Both directions under explicit settings.
    ///
    /// Every knob the settings carry is expressed on the GPU: the pyramid
    /// floor shapes the plan, the iteration cap and the smoothing sigma ride
    /// the per-level `Params` uniform, and the refinement count scales by
    /// depth exactly as the CPU's does. The vote-clustering radius stays a
    /// shared constant on both backends deliberately - the CPU's second pass
    /// uses the fixed `FLOW_SIGMA2` there too, so the two agree step for
    /// step. There is no refused configuration; a build error here is a
    /// pipeline fault, not a settings gap.
    pub fn flow_pair_with(
        &mut self,
        a: &Gray,
        b: &Gray,
        set: &crate::FlowSettings,
    ) -> Result<(FlowField, FlowField), FlowError> {
        if a.w != b.w || a.h != b.h {
            return Err(FlowError::DimensionMismatch);
        }
        if a.w < PATCH || a.h < PATCH {
            return Ok((FlowField::zeroed(a.w, a.h), FlowField::zeroed(b.w, b.h)));
        }
        self.ensure_plan(a.w, a.h, set)?;
        let Some(plan) = self.plan.as_ref() else {
            return Err(FlowError::Pipeline("plan missing".into()));
        };

        self.ctx
            .queue
            .write_buffer(&plan.levels[0].luma_a, 0, bytemuck::cast_slice(&a.data));
        self.ctx
            .queue
            .write_buffer(&plan.levels[0].luma_b, 0, bytemuck::cast_slice(&b.data));
        self.solve()
    }

    /// Both flow directions between two **GPU pictures** — the texture entry
    /// point (docs/08 §3.2).
    ///
    /// The pair a composite consumer measures never exists on the CPU: an
    /// adjustment layer's picture is the composite of everything beneath it and
    /// a Precomp's is a comp render, both textures on this device. The only
    /// step the buffer entry point has that this one lacks is the upload, so
    /// this converts each picture to the level-0 luma with one compute pass
    /// (`luma.wgsl`) and then runs the identical solver. Reading the two
    /// composites back to make CPU greys would cost several times what the
    /// measurement does.
    ///
    /// `set.divisor` shapes the working size exactly as [`crate::flow_grays`]
    /// does for decoded frames, and the field comes back at that working size —
    /// the caller scales it up ([`crate::field_to_size`]) as the decode path
    /// does. Both pictures must be the same size; anything else is an `Err`,
    /// and every `Err` is a degrade for the caller, never a fault.
    pub fn flow_pair_textures(
        &mut self,
        a: &wgpu::Texture,
        b: &wgpu::Texture,
        set: &crate::FlowSettings,
    ) -> Result<(FlowField, FlowField), FlowError> {
        let Some((ww, wh)) = self.plan_for(a, b, set)? else {
            let (ww, wh) = set.working_size(a.width() as usize, a.height() as usize);
            return Ok((FlowField::zeroed(ww, wh), FlowField::zeroed(ww, wh)));
        };
        let lumas = self.luma_binds(a, b, (ww, wh))?;
        let mut encoder = self
            .ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("dis-luma"),
            });
        self.record_luma(&mut encoder, &lumas, (ww, wh));
        self.ctx.queue.submit([encoder.finish()]);
        self.solve()
    }

    pub(crate) fn plan_for(
        &mut self,
        a: &wgpu::Texture,
        b: &wgpu::Texture,
        set: &crate::FlowSettings,
    ) -> Result<Option<(usize, usize)>, FlowError> {
        if a.width() != b.width() || a.height() != b.height() {
            return Err(FlowError::DimensionMismatch);
        }
        self.plan_of((a.width() as usize, a.height() as usize), set)
    }

    pub(crate) fn plan_of(
        &mut self,
        (w, h): (usize, usize),
        set: &crate::FlowSettings,
    ) -> Result<Option<(usize, usize)>, FlowError> {
        let (ww, wh) = set.working_size(w, h);
        if ww < PATCH || wh < PATCH {
            return Ok(None);
        }
        self.ensure_plan(ww, wh, set)?;
        Ok(Some((ww, wh)))
    }

    pub(crate) fn reserve(
        &self,
        bytes: u64,
    ) -> Result<Option<lumit_budget::Reservation>, FlowError> {
        self.ctx
            .reserve_waiting(bytes, self.stop, self.may_yield)
            .map_err(|_| FlowError::NoRoom)
    }

    pub(crate) fn luma_binds(
        &self,
        a: &wgpu::Texture,
        b: &wgpu::Texture,
        (ww, wh): (usize, usize),
    ) -> Result<[wgpu::BindGroup; 2], FlowError> {
        use wgpu::util::DeviceExt;
        let [luma_a, luma_b] = self.first_lumas()?;
        // The box factor the working size implies: `working_size` divides, so
        // this is the divisor it actually applied (1 when it declined to).
        let d = (a.width() as usize / ww.max(1)).max(1) as u32;
        let params = self
            .ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("dis-luma-params"),
                contents: bytemuck::bytes_of(&LumaParams {
                    w: ww as u32,
                    h: wh as u32,
                    sw: a.width(),
                    sh: a.height(),
                    d,
                    pad0: 0,
                    pad1: 0,
                    pad2: 0,
                }),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let bind = |tex: &wgpu::Texture, out: &wgpu::Buffer| {
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            self.ctx
                .device
                .create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("dis-luma"),
                    layout: &self.luma_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: params.as_entire_binding(),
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
                })
        };
        Ok([bind(a, luma_a), bind(b, luma_b)])
    }

    pub(crate) fn record_luma(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        lumas: &[wgpu::BindGroup; 2],
        (ww, wh): (usize, usize),
    ) {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("dis-luma"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.luma);
        for g in lumas {
            pass.set_bind_group(0, g, &[]);
            pass.dispatch_workgroups(ww.div_ceil(8) as u32, wh.div_ceil(8) as u32, 1);
        }
    }

    pub(crate) fn card(
        &self,
    ) -> Result<(&crate::card::CardPipelines, &crate::card::CardPlan), FlowError> {
        let plan = self.plan.as_ref();
        plan.map(|p| (&self.card, &p.card))
            .ok_or_else(|| FlowError::Pipeline("plan missing".into()))
    }

    pub(crate) fn spare(&self) -> &wgpu::Buffer {
        self.card.spare()
    }

    pub(crate) fn first_lumas(&self) -> Result<[&wgpu::Buffer; 2], FlowError> {
        let first = self.plan.as_ref().and_then(|p| p.levels.first());
        first
            .map(|l| [&l.luma_a, &l.luma_b])
            .ok_or_else(|| FlowError::Pipeline("plan missing".into()))
    }

    fn ensure_plan(
        &mut self,
        w: usize,
        h: usize,
        set: &crate::FlowSettings,
    ) -> Result<(), FlowError> {
        if self
            .plan
            .as_ref()
            .is_none_or(|p| p.w != w || p.h != h || p.set != *set)
        {
            self.plan = None;
            self.plan = Some(self.build_plan(w, h, set)?);
        }
        Ok(())
    }

    /// The solve itself, from level-0 lumas already in place to the two fields
    /// read back — shared by both entry points, so a composite is measured by
    /// the same algorithm a decoded frame is.
    fn solve(&mut self) -> Result<(FlowField, FlowField), FlowError> {
        self.ensure_staging()?;
        let Some(plan) = self.plan.as_ref() else {
            return Err(FlowError::Pipeline("plan missing".into()));
        };
        let Some((staging, _)) = plan.staging.as_ref() else {
            return Err(FlowError::Readback("staging missing".into()));
        };
        let mut encoder = self
            .ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("dis-flow"),
            });
        self.record_solve(&mut encoder);
        let n = (plan.w * plan.h * 16) as u64;
        encoder.copy_buffer_to_buffer(&plan.levels[0].dense_ab, 0, staging, 0, n);
        encoder.copy_buffer_to_buffer(&plan.levels[0].dense_ba, 0, staging, n, n);
        self.ctx.queue.submit([encoder.finish()]);

        let slice = staging.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.ctx.device.poll(wgpu::Maintain::Wait);
        rx.recv()
            .map_err(|e| FlowError::Readback(e.to_string()))?
            .map_err(|e| FlowError::Readback(e.to_string()))?;
        let data = slice.get_mapped_range();
        let vals: &[f32] = bytemuck::cast_slice(&data);
        let parse = |offset: usize| {
            let count = plan.w * plan.h;
            let mut f = FlowField::zeroed(plan.w, plan.h);
            for i in 0..count {
                f.u[i] = vals[offset + i * 4];
                f.v[i] = vals[offset + i * 4 + 1];
                f.valid[i] = u8::from(vals[offset + i * 4 + 2] > 0.5);
            }
            f
        };
        let fwd = parse(0);
        let bwd = parse(plan.w * plan.h * 4);
        drop(data);
        staging.unmap();
        Ok((fwd, bwd))
    }

    fn ensure_staging(&mut self) -> Result<(), FlowError> {
        let Some(plan) = self.plan.as_mut().filter(|p| p.staging.is_none()) else {
            return Ok(());
        };
        let size = (plan.w * plan.h * 16 * 2) as u64;
        let held = self
            .ctx
            .reserve_waiting(size, self.stop, self.may_yield)
            .map_err(|_| FlowError::NoRoom)?;
        let staging = self.ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("dis-staging"),
            size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        plan.staging = Some((staging, held));
        Ok(())
    }

    pub(crate) fn record_solve(&self, encoder: &mut wgpu::CommandEncoder) {
        let Some(plan) = self.plan.as_ref() else {
            return;
        };
        let levels = plan.levels.len();
        let wg = |n: usize| n.div_ceil(8) as u32;
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("dis-pyramid"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.pipelines.downsample);
            for (bg, w, h) in &plan.pyramid_binds {
                pass.set_bind_group(0, bg, &[]);
                pass.dispatch_workgroups(wg(*w), wg(*h), 1);
            }
            pass.set_pipeline(&self.pipelines.sobel);
            for (bg, w, h) in &plan.grad_binds {
                pass.set_bind_group(0, bg, &[]);
                pass.dispatch_workgroups(wg(*w), wg(*h), 1);
            }
        }
        // Coarse → fine, each direction. clear_buffer is an encoder-level op,
        // so each direction's coarsest init clear splits the passes.
        let (top_w, top_h) = (plan.levels[levels - 1].w, plan.levels[levels - 1].h);
        for per_level in &plan.dir_binds {
            encoder.clear_buffer(&plan.init, 0, Some((top_w * top_h * 16) as u64));
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("dis-solve"),
                timestamp_writes: None,
            });
            for lb in per_level {
                if let Some(up) = &lb.upsample {
                    pass.set_pipeline(&self.pipelines.upsample_init);
                    pass.set_bind_group(0, up, &[]);
                    pass.dispatch_workgroups(wg(lb.w), wg(lb.h), 1);
                }
                pass.set_pipeline(&self.pipelines.inverse_search);
                pass.set_bind_group(0, &lb.search, &[]);
                pass.dispatch_workgroups(wg(lb.npx), wg(lb.npy), 1);
                pass.set_pipeline(&self.pipelines.densify);
                pass.set_bind_group(0, &lb.densify, &[]);
                pass.dispatch_workgroups(wg(lb.w), wg(lb.h), 1);
                pass.set_pipeline(&self.pipelines.smooth);
                pass.set_bind_group(0, &lb.smooth, &[]);
                pass.dispatch_workgroups(wg(lb.w), wg(lb.h), 1);
                // DIS part three. Each fixed-point iteration
                // re-linearises about the current warp, then sweeps the
                // increment red-then-black VR_SOR times — the two colours are
                // what make a sequential solver a parallel one.
                for n in 0..lb.vr_outer {
                    pass.set_pipeline(if n == 0 {
                        &self.pipelines.vr_warp
                    } else {
                        &self.pipelines.vr_rewarp
                    });
                    pass.set_bind_group(0, &lb.vr_warp, &[]);
                    pass.dispatch_workgroups(wg(lb.w), wg(lb.h), 1);
                    pass.set_pipeline(&self.pipelines.vr_deriv);
                    pass.set_bind_group(0, &lb.vr_deriv, &[]);
                    pass.dispatch_workgroups(wg(lb.w), wg(lb.h), 1);
                    pass.set_pipeline(&self.pipelines.vr_sor);
                    pass.set_bind_group(0, &lb.vr_sor, &[]);
                    let tiles = |n: usize| n.div_ceil(SOR_TILE) as u32;
                    pass.dispatch_workgroups(tiles(lb.w), tiles(lb.h), 1);
                    pass.set_pipeline(&self.pipelines.vr_sor_rest);
                    pass.set_bind_group(0, &lb.vr_sor_rest, &[]);
                    pass.dispatch_workgroups(tiles(lb.w), tiles(lb.h), 1);
                }
                if lb.vr_outer > 0 {
                    if let Some(pick) = &lb.vr_pick {
                        pass.set_pipeline(&self.pipelines.vr_pick);
                        pass.set_bind_group(0, pick, &[]);
                        pass.dispatch_workgroups(wg(lb.w), wg(lb.h), 1);
                    }
                    pass.set_pipeline(&self.pipelines.vr_finish);
                    pass.set_bind_group(0, &lb.vr_finish, &[]);
                    pass.dispatch_workgroups(wg(lb.w), wg(lb.h), 1);
                }
            }
        }
    }

    /// A bind group with `slots` filled and everything else pointing at the
    /// dummy buffer (the layout is shared by all six kernels).
    fn bind(&self, params: &wgpu::Buffer, slots: &[(u32, &wgpu::Buffer)]) -> wgpu::BindGroup {
        let buffer_for = |binding: u32| -> &wgpu::Buffer {
            let dummy = if binding >= 6 {
                &self.dummy_rw
            } else {
                &self.dummy_ro
            };
            slots
                .iter()
                .find(|(b, _)| *b == binding)
                .map_or(dummy, |(_, buf)| buf)
        };
        let entries: Vec<wgpu::BindGroupEntry> = (0..8)
            .map(|binding| wgpu::BindGroupEntry {
                binding,
                resource: if binding == 0 {
                    params.as_entire_binding()
                } else {
                    buffer_for(binding).as_entire_binding()
                },
            })
            .collect();
        self.ctx
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("dis-flow"),
                layout: &self.layout,
                entries: &entries,
            })
    }

    fn build_plan(&self, w: usize, h: usize, set: &crate::FlowSettings) -> Result<Plan, FlowError> {
        // The same level dims the CPU pyramid produces.
        let floor = (set.min_level_dim as usize).max(PATCH);
        let mut dims = vec![(w, h)];
        loop {
            let (lw, lh) = dims[dims.len() - 1];
            let next = ((lw / 2).max(1), (lh / 2).max(1));
            if next.0.min(next.1) < floor {
                break;
            }
            dims.push(next);
        }
        let levels_bytes: usize = dims.iter().map(|&(lw, lh)| lw * lh * 72).sum();
        let np0 = patch_count(w) * patch_count(h);
        let held = self.reserve((levels_bytes + w * h * 80 + np0 * 16) as u64)?;
        self.ctx
            .device
            .push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        self.ctx
            .device
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let buf = |label: &str, bytes: usize| {
            self.ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: bytes as u64,
                usage: wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::COPY_DST
                    | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            })
        };
        let mut levels = Vec::with_capacity(dims.len());
        for (l, &(lw, lh)) in dims.iter().enumerate() {
            let (npx, npy) = (patch_count(lw), patch_count(lh));
            let (pw, ph) = if l > 0 { dims[l - 1] } else { (lw, lh) };
            let (cw, ch) = if l + 1 < dims.len() {
                dims[l + 1]
            } else {
                (lw, lh)
            };
            let params = Params {
                w: lw as u32,
                h: lh as u32,
                pw: pw as u32,
                ph: ph as u32,
                cw: cw as u32,
                ch: ch as u32,
                npx: npx as u32,
                npy: npy as u32,
                iters: set.iterations,
                flow_sigma2: set.flow_sigma2(),
                pad0: 0,
                pad1: 0,
            };
            let pbuf = self.ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("dis-params"),
                size: std::mem::size_of::<Params>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.ctx
                .queue
                .write_buffer(&pbuf, 0, bytemuck::bytes_of(&params));
            levels.push(Level {
                w: lw,
                h: lh,
                npx,
                npy,
                luma_a: buf("dis-luma-a", lw * lh * 4),
                luma_b: buf("dis-luma-b", lw * lh * 4),
                grad_a: buf("dis-grad-a", lw * lh * 16),
                grad_b: buf("dis-grad-b", lw * lh * 16),
                dense_ab: buf("dis-dense-ab", lw * lh * 16),
                dense_ba: buf("dis-dense-ba", lw * lh * 16),
                params: pbuf,
            });
        }
        let init = buf("dis-init", w * h * 16);
        let tmp = buf("dis-tmp", w * h * 16);
        let patch = buf("dis-patch", np0 * 16);
        // Refinement scratch, sized for L0 and reused at every level and in
        // both directions — a level only ever uses its own w×h prefix, and the
        // levels run one at a time.
        let warp = buf("dis-vr-warp", w * h * 16);
        let warp2 = buf("dis-vr-warp2", w * h * 16);
        let duv = buf("dis-vr-duv", w * h * 16);
        let mut pyramid_binds = Vec::new();
        for l in 1..levels.len() {
            let lv = &levels[l];
            pyramid_binds.push((
                self.bind(&lv.params, &[(1, &levels[l - 1].luma_a), (7, &lv.luma_a)]),
                lv.w,
                lv.h,
            ));
            pyramid_binds.push((
                self.bind(&lv.params, &[(1, &levels[l - 1].luma_b), (7, &lv.luma_b)]),
                lv.w,
                lv.h,
            ));
        }
        let mut grad_binds = Vec::new();
        for lv in &levels {
            grad_binds.push((
                self.bind(&lv.params, &[(1, &lv.luma_a), (6, &lv.grad_a)]),
                lv.w,
                lv.h,
            ));
            grad_binds.push((
                self.bind(&lv.params, &[(1, &lv.luma_b), (6, &lv.grad_b)]),
                lv.w,
                lv.h,
            ));
        }
        let mut dir_binds: Vec<Vec<LevelBinds>> = Vec::with_capacity(2);
        for dir_ab in [true, false] {
            let mut per_level = Vec::with_capacity(levels.len());
            for l in (0..levels.len()).rev() {
                let lv = &levels[l];
                let finest = l == 0;
                let (luma_t, luma_o, grad_t, grad_o) = if dir_ab {
                    (&lv.luma_a, &lv.luma_b, &lv.grad_a, &lv.grad_b)
                } else {
                    (&lv.luma_b, &lv.luma_a, &lv.grad_b, &lv.grad_a)
                };
                let dense = if dir_ab { &lv.dense_ab } else { &lv.dense_ba };
                let upsample = if l + 1 < levels.len() {
                    let coarser = &levels[l + 1];
                    let src = if dir_ab {
                        &coarser.dense_ab
                    } else {
                        &coarser.dense_ba
                    };
                    Some(self.bind(&lv.params, &[(4, src), (6, &init)]))
                } else {
                    None
                };
                per_level.push(LevelBinds {
                    upsample,
                    search: self.bind(
                        &lv.params,
                        &[
                            (1, luma_t),
                            (2, luma_o),
                            (3, grad_t),
                            (4, &init),
                            (6, &patch),
                        ],
                    ),
                    densify: self.bind(
                        &lv.params,
                        &[(1, luma_t), (2, luma_o), (4, &init), (5, &patch), (6, &tmp)],
                    ),
                    smooth: self.bind(&lv.params, &[(1, luma_t), (4, &tmp), (6, dense)]),
                    // Refinement. `grad_o` is the *other* frame's
                    // Sobel, which is what vr_warp samples along the flow;
                    // every later pass wants the template's instead.
                    vr_warp: self.bind(
                        &lv.params,
                        &[
                            (1, luma_t),
                            (2, luma_o),
                            (3, grad_o),
                            (4, dense),
                            (6, &warp),
                            (7, &duv),
                        ],
                    ),
                    vr_deriv: self.bind(&lv.params, &[(4, &warp), (6, &warp2)]),
                    vr_sor: self.bind(
                        &lv.params,
                        &[(3, grad_t), (4, &warp), (5, &warp2), (6, &duv), (7, &tmp)],
                    ),
                    vr_sor_rest: self.bind(
                        &lv.params,
                        &[(3, grad_t), (4, &warp), (5, &warp2), (6, &tmp), (7, &duv)],
                    ),
                    vr_pick: finest.then(|| {
                        let slots = [(1, luma_t), (2, luma_o), (4, &duv), (6, &tmp)];
                        self.bind(&lv.params, &slots)
                    }),
                    vr_finish: self.bind(
                        &lv.params,
                        &[
                            (1, luma_t),
                            (2, luma_o),
                            (3, grad_t),
                            (4, if finest { &tmp } else { &duv }),
                            (6, dense),
                        ],
                    ),
                    w: lv.w,
                    h: lv.h,
                    npx: lv.npx,
                    npy: lv.npy,
                    // The oracle scales the iteration count by depth from the
                    // coarsest level; `per_level` is built coarse-first, so
                    // that is simply how many levels have been pushed already.
                    vr_outer: set.refine_iters as usize * (per_level.len() + 1),
                });
            }
            dir_binds.push(per_level);
        }
        let card = crate::card::CardPlan::new(
            &self.ctx,
            &self.card,
            (w, h),
            [&levels[0].dense_ab, &levels[0].dense_ba],
            [&warp, &warp2],
            (&init, &duv, &tmp),
            &levels[0].luma_a,
        );
        let plan = Plan {
            w,
            h,
            set: *set,
            levels,
            init,
            staging: None,
            card,
            _held: held,
            pyramid_binds,
            grad_binds,
            dir_binds,
        };
        let faults = [(); 2].map(|()| pollster::block_on(self.ctx.device.pop_error_scope()));
        if let Some(e) = faults.into_iter().flatten().next() {
            return Err(FlowError::Pipeline(e.to_string()));
        }
        Ok(plan)
    }
}

impl crate::FlowEngine {
    pub fn let_go_of_scratch(&mut self) {
        if let Some(gpu) = self.gpu.as_mut() {
            gpu.plan = None;
        }
        self.between.let_go();
    }
}

impl crate::FlowEngine {
    #[must_use]
    pub fn yielding(self, stop: fn() -> bool) -> Self {
        let mut engine = self.stopping(stop);
        if let Some(gpu) = engine.gpu.as_mut() {
            gpu.may_yield = true;
        }
        engine
    }

    #[must_use]
    pub fn stopping(mut self, stop: fn() -> bool) -> Self {
        if let Some(gpu) = self.gpu.as_mut() {
            gpu.stop = Some(stop);
        }
        self
    }
}
