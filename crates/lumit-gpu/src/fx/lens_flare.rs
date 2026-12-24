//! The Lens flare GPU pipeline (docs/08 §3.27, docs/impl/lens-flare.md):
//! a coarse probe that finds where in the pupil each ghost's light gets
//! through, the ray trace over just that part, the deposit that sums the
//! rays into the flare image, the Matte-mode source detection, and the
//! combine kernel. The engine-pure maths and the bake live in
//! `lumit_core::fx::lens_flare`; this module consumes pre-baked data
//! through [`FlareBakeData`] (the caller converts, keeping this crate
//! lumit-core-free in production, exactly as the effect op structs do).
//!
//! In plain terms: every frame, a few hundred thousand tiny ray programs
//! push light through the chosen lens on the graphics card — once per flare
//! source — and each ray that survives dabs its share of the light onto a
//! flare image, spread over the little patch its neighbours say it covers;
//! one last pass lays that (plus a baked starburst sprite per source) over
//! the picture. In Matte mode the sources themselves are found on the card
//! first: the matte layer's brightest points, detected by two small kernels.
//! The slow maths — finding a lens's ghosts and weighing them — never runs here;
//! it arrives as tables baked on the CPU and cached by the lens's own hash. The
//! iris in front of that lens is quick, so its starburst is made here in the
//! frame that first needs it.

pub mod combine;
pub mod deposit;
pub mod detect;
pub mod iris;
pub mod tables;
pub mod trace;

use crate::GpuContext;
use deposit::{accum_buffer, scratch_buffer, Scratch};
use iris::{iris_key, GpuBaked, IrisFx};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use tables::{upload_glass, FlareBake, FlareBakeData, GpuGlass, LensFlareOp};

pub(super) const DETECT_WGSL: &str = concat!(
    include_str!("../fx_lens_flare_light.wgsl"),
    include_str!("../fx_lens_flare_detect.wgsl")
);

pub struct LensFlareFx {
    depth_pass: OnceLock<(wgpu::BindGroupLayout, wgpu::ComputePipeline)>,
    probe: wgpu::ComputePipeline,
    slide: wgpu::ComputePipeline,
    look: wgpu::ComputePipeline,
    aim: wgpu::ComputePipeline,
    trace: [wgpu::ComputePipeline; 2],
    barrel: OnceLock<[wgpu::ComputePipeline; 2]>,
    detect_tiles: wgpu::ComputePipeline,
    detect_count: wgpu::ComputePipeline,
    detect_pick: wgpu::ComputePipeline,
    detect_gather: wgpu::ComputePipeline,
    detect_shape: wgpu::ComputePipeline,
    /// The splat deposit and its resolve: the accumulation moved off
    /// the raster blender, which could only sum in the flare buffer's fp16.
    deposit: wgpu::ComputePipeline,
    resolve: wgpu::ComputePipeline,
    blur: wgpu::ComputePipeline,
    glow: wgpu::ComputePipeline,
    combine: wgpu::ComputePipeline,
    trace_layout: wgpu::BindGroupLayout,
    detect_layout: wgpu::BindGroupLayout,
    deposit_layout: wgpu::BindGroupLayout,
    resolve_layout: wgpu::BindGroupLayout,
    blur_layout: wgpu::BindGroupLayout,
    glow_layout: wgpu::BindGroupLayout,
    combine_layout: wgpu::BindGroupLayout,
    /// Baked lenses keyed by `glass_key`. The mutex is held only for
    /// get/insert — never across an upload or a submit.
    cache: Mutex<BakeCache<Arc<GpuGlass>>>,
    irises: Mutex<BakeCache<Arc<GpuBaked>>>,
    iris: IrisFx,
    /// An idle [`Scratch`] waiting to be used again, at most one deep: two
    /// flares rendering at once (two open projects) is possible but not the
    /// case worth holding memory for, so a second render makes its own and
    /// whichever finishes first keeps the slot.
    scratch: Mutex<Option<Scratch>>,
    /// The off-thread bake, when this engine is allowed one. `None`
    /// until the first deferred miss, and never built at all on an engine
    /// whose bakes must be exact — the exporter's (see
    /// [`FxEngine::set_deferred_flare_bakes`]).
    baker: OnceLock<Option<Baker<FlareBakeData>>>,
    /// Whether a miss may render the previous lens while the bake is made
    /// beside the frame. Off by default: an engine that has not been told
    /// otherwise bakes inside the frame exactly as it did before, so a path
    /// that has not opted in — the exporter's — cannot draw a provisional
    /// picture by omission.
    pub(super) deferred: std::sync::atomic::AtomicBool,
    /// The key of the last bake a frame actually drew with, which is what a
    /// frame whose own bake is not ready falls back to.
    last_drawn: Mutex<Option<u64>>,
    in_flight: Mutex<HashSet<u64>>,
    /// Bakes the thread has finished that no frame has uploaded yet. Filled
    /// by [`Self::poll_landed`] — which any thread may call, no device needed
    /// — and drained by [`Self::collect`] on the render thread. This split is
    /// what lets an *idle* worker notice a bake has landed: `bake_pending`
    /// used to read `in_flight`, which only `collect` cleared, and `collect`
    /// only ran inside a frame render — so after the bake finished, the
    /// republish tick saw "still pending" forever and the picture stayed one
    /// lens behind until the user happened to move the playhead.
    landed: Mutex<Vec<(u64, FlareBakeData)>>,
    /// Bumped whenever a bake is queued and again when one lands. A frame
    /// rendered across a change of this number may have drawn a lens other
    /// than the one its parameters name, so the caller must not file it under
    /// a name that says otherwise — see `FxEngine::flare_bake_generation`.
    pub(super) generation: AtomicU64,
    /// Bumped each time a frame actually drew **something other than** the
    /// bake its parameters name — the deferred fallback to the previous lens,
    /// or no flare at all because there is no previous lens yet.
    ///
    /// This is the precise form of the question the generation could only
    /// answer roughly. The generation moves when a bake is *queued*, which
    /// says a bake is being made somewhere, not that this frame drew the
    /// wrong optics — and while a keyframed aperture keeps one queued, that
    /// was every frame of every comp, flare or no flare.
    pub(super) substitutions: AtomicU64,
    pub(super) kept: super::flare_keep::KeptFlares,
}

use super::baker::{BakeJob, Baker};

pub(super) struct BakeCache<T> {
    by_key: HashMap<u64, T>,
    order: std::collections::VecDeque<u64>,
    cap: usize,
}

impl<T: Clone> BakeCache<T> {
    pub(super) fn new(cap: usize) -> Self {
        Self {
            by_key: HashMap::new(),
            order: std::collections::VecDeque::new(),
            cap: cap.max(1),
        }
    }

    pub(super) fn get(&self, key: u64) -> Option<T> {
        self.by_key.get(&key).cloned()
    }

    /// Remember `value` under `key`, evicting oldest-first to stay at the
    /// cap. Returns whatever the key holds afterwards — an existing entry
    /// wins, so a racing double-build leaves the map single-valued.
    pub(super) fn insert(&mut self, key: u64, value: T) -> T {
        if let Some(held) = self.by_key.get(&key) {
            return held.clone();
        }
        while self.by_key.len() >= self.cap {
            match self.order.pop_front() {
                Some(oldest) => {
                    self.by_key.remove(&oldest);
                }
                // Unreachable while the two stay in step, but a cache may
                // never grow without bound on the strength of an invariant.
                None => self.by_key.clear(),
            }
        }
        self.order.push_back(key);
        self.by_key.insert(key, value.clone());
        value
    }
}

/// The Lens flare's pipelines, built on a thread of their own.
///
/// # In plain terms
///
/// Compiling a shader is the graphics card's driver turning our code into
/// something it can run, and it happens when the program starts rather than
/// when it was written. Most of Lumit's kernels take a few milliseconds each.
/// The flare's ray tracer is not most kernels — it is the largest shader in the
/// program by a distance, and on a real card its three pipelines take about six
/// and a half seconds to compile.
///
/// That was six and a half seconds between opening a project and seeing
/// anything at all, because the render worker built every pipeline before it
/// would answer its first request — including for a composition with nothing in
/// it, and for the overwhelming majority of projects that contain no lens flare
/// at all. So the flare's pipelines are built on a background thread while the
/// rest of the engine gets on with the first frame, and the first frame that
/// actually draws a flare waits for that thread to finish. By then it long
/// since has.
///
/// Nothing about what the effect *draws* changes: this is only about when the
/// compiling happens.
pub(super) struct LazyFlare {
    /// For the fallback build: a device handle is cheap to hold (it is a
    /// reference-counted handle, not a copy of the card).
    device: wgpu::Device,
    /// The working format this set is built for — held for the fallback build,
    /// which happens too late to ask a context.
    format: wgpu::TextureFormat,
    building: Mutex<Option<std::thread::JoinHandle<LensFlareFx>>>,
    ready: OnceLock<LensFlareFx>,
    /// [`FxEngine::set_deferred_flare_bakes`] can be answered before there is
    /// an engine to tell — the worker sets it at start-up, which is precisely
    /// the moment this exists to keep free. Held here and applied on build.
    deferred: AtomicBool,
}

impl LazyFlare {
    pub(super) fn spawn(ctx: &GpuContext) -> Self {
        let device = ctx.device.clone();
        // The format is taken now, with the context in hand: this engine is
        // built once for one working depth, and the map that owns it keeps one
        // per depth (see `Parts::fx`).
        let format = ctx.working();
        let building = std::thread::Builder::new()
            .name("lumit-flare-pipelines".into())
            .spawn({
                let device = device.clone();
                move || LensFlareFx::with_device(&device, format)
            })
            .ok();
        Self {
            device,
            format,
            building: Mutex::new(building),
            ready: OnceLock::new(),
            deferred: AtomicBool::new(false),
        }
    }

    /// The engine, waiting for the background build if it has not landed.
    ///
    /// A machine that would give us no thread, or a build thread that died,
    /// builds here instead — slowly, but on the path that actually needs it
    /// rather than never.
    pub(super) fn get(&self) -> &LensFlareFx {
        self.ready.get_or_init(|| {
            let built = self
                .building
                .lock()
                .ok()
                .and_then(|mut held| held.take())
                .and_then(|thread| thread.join().ok())
                .unwrap_or_else(|| LensFlareFx::with_device(&self.device, self.format));
            built
                .deferred
                .store(self.deferred.load(Ordering::Relaxed), Ordering::Relaxed);
            built
        })
    }

    /// The engine only if it is already built — for the questions asked on
    /// every frame (is a bake pending? what generation are we on?), which must
    /// never be the thing that waits for a compile. Neither has an answer worth
    /// having before the first flare is drawn anyway: nothing has been baked.
    pub(super) fn ready(&self) -> Option<&LensFlareFx> {
        self.ready.get()
    }

    pub(super) fn set_deferred(&self, deferred: bool) {
        self.deferred.store(deferred, Ordering::Relaxed);
        if let Some(lf) = self.ready.get() {
            lf.deferred.store(deferred, Ordering::Relaxed);
        }
    }

    /// Forget every bake, count and policy the last renderer left here, so
    /// an engine handed on ([`crate::SharedGpu`]) starts the way a new one
    /// would. An engine still building has nothing to forget.
    pub(super) fn reset(&self) {
        self.deferred.store(false, Ordering::Relaxed);
        if let Some(lf) = self.ready.get() {
            lf.reset();
        }
    }
}

impl LensFlareFx {
    /// See [`Self::cache`]. A lens is a surface buffer and its vignettes, about
    /// a megabyte, so holding a couple of dozen costs less than one preview
    /// frame's working set and covers trying lenses — the way the picker is
    /// actually used.
    const CACHE_CAP: usize = 24;

    const IRIS_CAP: usize = 12;

    /// Everything here is built from the device alone, which is what lets
    /// [`LazyFlare`] build it on a thread that has no `GpuContext` to hand.
    pub(super) fn with_device(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let storage_entry =
            |binding: u32, read_only: bool, vis: wgpu::ShaderStages| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: vis,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            };
        let uniform_entry = |binding: u32, vis: wgpu::ShaderStages| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: vis,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let texture_entry = |binding: u32, vis: wgpu::ShaderStages| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: vis,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };

        let c = wgpu::ShaderStages::COMPUTE;
        let trace_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx-lens-flare-trace-layout"),
            entries: &[
                storage_entry(0, true, c),
                storage_entry(1, true, c),
                storage_entry(2, false, c),
                storage_entry(3, false, c),
                storage_entry(4, false, c),
                uniform_entry(5, c),
                storage_entry(6, true, c),
                storage_entry(7, true, c),
                storage_entry(8, true, c),
            ],
        });
        let detect_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx-lens-flare-detect-layout"),
            entries: &[
                texture_entry(0, c),
                storage_entry(1, false, c),
                storage_entry(2, false, c),
                uniform_entry(3, c),
                storage_entry(4, false, c),
            ],
        });
        let store_entry = |binding: u32, format: wgpu::TextureFormat| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: c,
            ty: wgpu::BindingType::StorageTexture {
                access: wgpu::StorageTextureAccess::WriteOnly,
                format,
                view_dimension: wgpu::TextureViewDimension::D2,
            },
            count: None,
        };
        let deposit_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx-lens-flare-deposit-layout"),
            entries: &[
                storage_entry(0, true, c),
                storage_entry(1, false, c),
                uniform_entry(2, c),
                storage_entry(5, true, c),
                storage_entry(6, true, c),
            ],
        });
        let resolve_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx-lens-flare-resolve-layout"),
            entries: &[
                uniform_entry(2, c),
                store_entry(3, format),
                storage_entry(4, true, c),
                storage_entry(6, true, c),
            ],
        });
        let blur_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx-lens-flare-blur-layout"),
            entries: &[
                texture_entry(0, c),
                store_entry(1, format),
                uniform_entry(2, c),
            ],
        });
        let glow_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx-lens-flare-glow-layout"),
            entries: &[
                texture_entry(2, c),
                uniform_entry(4, c),
                storage_entry(5, true, c),
                texture_entry(6, c),
                store_entry(7, wgpu::TextureFormat::Rgba32Float),
                uniform_entry(8, c),
            ],
        });
        let combine_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx-lens-flare-combine-layout"),
            entries: &[
                texture_entry(0, c),
                texture_entry(1, c),
                texture_entry(2, c),
                store_entry(3, format),
                uniform_entry(4, c),
                storage_entry(5, true, c),
                texture_entry(6, c),
            ],
        });

        let kernel = |text: &'static str| wgpu::ShaderSource::Wgsl(super::at_depth(format, text));
        let trace_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fx-lens-flare-trace"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("../fx_lens_flare_light.wgsl"),
                    include_str!("../fx_lens_flare_trace.wgsl")
                )
                .into(),
            ),
        });
        let detect_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fx-lens-flare-detect"),
            source: wgpu::ShaderSource::Wgsl(DETECT_WGSL.into()),
        });
        let deposit_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fx-lens-flare-deposit"),
            source: kernel(concat!(
                include_str!("../fx_lens_flare_light.wgsl"),
                include_str!("../fx_lens_flare_deposit.wgsl")
            )),
        });
        let combine_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fx-lens-flare-combine"),
            source: kernel(concat!(
                include_str!("../fx_lens_flare_light.wgsl"),
                include_str!("../fx_lens_flare_glow.wgsl"),
                include_str!("../fx_lens_flare_combine.wgsl")
            )),
        });
        let blur_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fx-lens-flare-blur"),
            source: kernel(include_str!("../fx_lens_flare_blur.wgsl")),
        });

        let trace_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fx-lens-flare-trace-pl"),
            bind_group_layouts: &[&trace_layout],
            push_constant_ranges: &[],
        });
        // Each is started here and collected below, so they compile
        // side by side and not one after another.
        let compute = |entry: &'static str,
                       label: &'static str,
                       module: &wgpu::ShaderModule,
                       pl: &wgpu::PipelineLayout| {
            let (device, module, pl) = (device.clone(), module.clone(), pl.clone());
            crate::compiling::Compiling::start(move || {
                device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(label),
                    layout: Some(&pl),
                    module: &module,
                    entry_point: Some(entry),
                    // wgpu zeroes workgroup memory first unless told not to,
                    // and FXC takes five seconds to compile that for the
                    // blur's line cache. The blur and the tile detect each
                    // write every slot before reading any, so nothing is
                    // lost by leaving it out.
                    compilation_options: wgpu::PipelineCompilationOptions {
                        zero_initialize_workgroup_memory: false,
                        ..Default::default()
                    },
                    cache: None,
                })
            })
        };
        let lean = compute("lean", "fx-lens-flare-lean", &trace_mod, &trace_pl);
        let trace = compute("trace", "fx-lens-flare-trace", &trace_mod, &trace_pl);
        let probe = compute("probe", "fx-lens-flare-probe", &trace_mod, &trace_pl);
        let slide = compute("slide", "fx-lens-flare-slide", &trace_mod, &trace_pl);
        let look = compute("look", "fx-lens-flare-look", &trace_mod, &trace_pl);
        let aim = compute("aim", "fx-lens-flare-aim", &trace_mod, &trace_pl);

        let detect_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fx-lens-flare-detect-pl"),
            bind_group_layouts: &[&detect_layout],
            push_constant_ranges: &[],
        });
        let [detect_tiles, detect_count, detect_pick, detect_gather, detect_shape] = [
            ("detect_tiles", "fx-lens-flare-detect-tiles"),
            ("detect_count", "fx-lens-flare-detect-count"),
            ("detect_pick", "fx-lens-flare-detect-pick"),
            ("detect_gather", "fx-lens-flare-detect-gather"),
            ("detect_shape", "fx-lens-flare-detect-shape"),
        ]
        .map(|(entry, label)| compute(entry, label, &detect_mod, &detect_pl));

        let deposit_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fx-lens-flare-deposit-pl"),
            bind_group_layouts: &[&deposit_layout],
            push_constant_ranges: &[],
        });
        // Two entry points over one layout: the scatter, then the
        // single write into the fp16 texture. There is no raster pipeline any
        // more — the blender was the thing that could not add in f32.
        let deposit = compute(
            "deposit",
            "fx-lens-flare-deposit",
            &deposit_mod,
            &deposit_pl,
        );
        let resolve_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fx-lens-flare-resolve-pl"),
            bind_group_layouts: &[&resolve_layout],
            push_constant_ranges: &[],
        });
        let resolve = compute(
            "resolve",
            "fx-lens-flare-resolve",
            &deposit_mod,
            &resolve_pl,
        );
        let combine_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fx-lens-flare-combine-pl"),
            bind_group_layouts: &[&combine_layout],
            push_constant_ranges: &[],
        });
        let combine = compute(
            "combine",
            "fx-lens-flare-combine",
            &combine_mod,
            &combine_pl,
        );
        let glow_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fx-lens-flare-glow-pl"),
            bind_group_layouts: &[&glow_layout],
            push_constant_ranges: &[],
        });
        let glow = compute("glow", "fx-lens-flare-glow", &combine_mod, &glow_pl);
        let blur_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fx-lens-flare-blur-pl"),
            bind_group_layouts: &[&blur_layout],
            push_constant_ranges: &[],
        });
        let blur = compute("blur", "fx-lens-flare-blur", &blur_mod, &blur_pl);

        Self {
            trace: [lean.wait(), trace.wait()],
            barrel: OnceLock::new(),
            probe: probe.wait(),
            slide: slide.wait(),
            look: look.wait(),
            aim: aim.wait(),
            detect_tiles: detect_tiles.wait(),
            detect_count: detect_count.wait(),
            detect_pick: detect_pick.wait(),
            detect_gather: detect_gather.wait(),
            detect_shape: detect_shape.wait(),
            deposit: deposit.wait(),
            resolve: resolve.wait(),
            blur: blur.wait(),
            glow: glow.wait(),
            combine: combine.wait(),
            trace_layout,
            detect_layout,
            deposit_layout,
            resolve_layout,
            blur_layout,
            glow_layout,
            combine_layout,
            cache: Mutex::new(BakeCache::new(Self::CACHE_CAP)),
            irises: Mutex::new(BakeCache::new(Self::IRIS_CAP)),
            iris: IrisFx::new(device),
            scratch: Mutex::new(None),
            baker: OnceLock::new(),
            depth_pass: OnceLock::new(),
            deferred: std::sync::atomic::AtomicBool::new(false),
            last_drawn: Mutex::new(None),
            in_flight: Mutex::new(HashSet::new()),
            landed: Mutex::new(Vec::new()),
            generation: AtomicU64::new(0),
            substitutions: AtomicU64::new(0),
            kept: Default::default(),
        }
    }

    /// The lens `op` names, seen through its iris, or `None` when there is no
    /// lens to draw with yet.
    ///
    /// The iris is always the frame's own. The glass has two behaviours, chosen
    /// by [`FxEngine::set_deferred_flare_bakes`]:
    ///
    /// - **Exact** (the default, and what an export runs): a miss bakes here
    ///   and now, outside the lock. A racing double-build is harmless — the
    ///   bake is a pure function — and the insert keeps whichever landed first.
    /// - **Deferred** (the Viewer): a miss hands the bake to the bake
    ///   thread and answers with the lens the last frame drew, so choosing a
    ///   lens is a wait you can watch rather than half a second of stopped
    ///   picture. With nothing drawn yet the answer is `None` and the flare
    ///   sits this frame out.
    ///
    /// Determinism is untouched either way: the bake is the same pure function
    /// of the same key wherever it runs, and the frame that finally draws the
    /// new lens is the frame the exact path would have drawn. What the caller
    /// must not do is *name* a provisional frame as though it were the real
    /// one — see [`FxEngine::flare_bake_generation`].
    fn baked(&self, ctx: &GpuContext, op: &LensFlareOp, bake: &FlareBake) -> Option<Arc<GpuBaked>> {
        // Anything the bake thread finished since the last frame, uploaded
        // here — on the render thread, which is the only thread that may
        // touch the device.
        self.collect(ctx);

        if self.deferred.load(Ordering::Relaxed) && self.glass_held(op.glass_key).is_none() {
            self.queue(op.glass_key, bake);

            // From here the frame draws something its parameters do not name,
            // so it is not a frame anybody may bank. Counted once, whether a
            // previous lens stands in or nothing does.
            self.substitutions.fetch_add(1, Ordering::Relaxed);

            // The lens the last frame drew. Not "any cached bake": stepping
            // back and forth through the picker must show the lens you just
            // left, not whichever entry the map happens to hold.
            let previous = self.last_drawn.lock().ok().and_then(|held| *held)?;
            let glass = self.glass_held(previous)?;
            return Some(self.through_iris(ctx, previous, op, glass, bake));
        }

        let baked = self.baked_exact(ctx, op, bake);
        self.remember_drawn(op.glass_key);
        Some(baked)
    }

    fn glass_held(&self, key: u64) -> Option<Arc<GpuGlass>> {
        self.cache.lock().ok().and_then(|cache| cache.get(key))
    }

    fn through_iris(
        &self,
        ctx: &GpuContext,
        glass_key: u64,
        op: &LensFlareOp,
        glass: Arc<GpuGlass>,
        bake: &FlareBake,
    ) -> Arc<GpuBaked> {
        let key = iris_key(glass_key, op.bake_key);
        let held = self.irises.lock().ok().and_then(|irises| irises.get(key));
        if let Some(hit) = held {
            return hit;
        }
        let iris = (bake.iris)(glass.native_fstop);
        let built = Arc::new(self.iris.look_through(ctx, glass, iris));
        match self.irises.lock() {
            Ok(mut irises) => irises.insert(key, built),
            Err(_) => built,
        }
    }

    fn remember_drawn(&self, key: u64) {
        if let Ok(mut held) = self.last_drawn.lock() {
            *held = Some(key);
        }
    }

    /// Hand one bake to the bake thread, once per key. A key already in flight
    /// is not queued again, and a bake thread that cannot be started leaves
    /// the key unqueued — the next frame simply asks again.
    fn queue(&self, key: u64, bake: &FlareBake) {
        {
            let Ok(mut flight) = self.in_flight.lock() else {
                return;
            };
            if !flight.insert(key) {
                return;
            }
        }
        let queued = self
            .baker
            .get_or_init(|| Baker::start("lumit-flare-bake"))
            .as_ref()
            .is_some_and(|baker| {
                baker
                    .jobs
                    .send(BakeJob {
                        key,
                        bake: Arc::clone(&bake.glass),
                    })
                    .is_ok()
            });
        if queued {
            // Queued, so this frame is drawing something other than what its
            // parameters name; the caller reads this to decide whether the
            // frame may be filed under that name.
            self.generation.fetch_add(1, Ordering::Relaxed);
        } else if let Ok(mut flight) = self.in_flight.lock() {
            flight.remove(&key);
        }
    }

    /// See [`LazyFlare::reset`]. A bake still on the thread is waited for
    /// first, so it cannot surface later as a lens nobody there asked for.
    pub(super) fn reset(&self) {
        let deadline = web_time::Instant::now() + std::time::Duration::from_secs(30);
        while self.bake_pending() && web_time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        if let Ok(mut cache) = self.cache.lock() {
            *cache = BakeCache::new(Self::CACHE_CAP);
        }
        if let Ok(mut irises) = self.irises.lock() {
            *irises = BakeCache::new(Self::IRIS_CAP);
        }
        if let Ok(mut landed) = self.landed.lock() {
            landed.clear();
        }
        if let Ok(mut flight) = self.in_flight.lock() {
            flight.clear();
        }
        if let Ok(mut last) = self.last_drawn.lock() {
            *last = None;
        }
        self.kept.clear();
        self.generation.store(0, Ordering::Relaxed);
        self.substitutions.store(0, Ordering::Relaxed);
        self.deferred.store(false, Ordering::Relaxed);
    }

    /// Take everything the bake thread has finished off its channel: clear
    /// each key from the in-flight list, bump the generation, and park the
    /// data for [`Self::collect`] to upload. Needs no device, so **any**
    /// thread may call it — which is the point: the worker's idle tick asks
    /// `bake_pending` between frames, and a landed bake must read as landed
    /// there, not only once a frame render happens to come by.
    fn poll_landed(&self) {
        let Some(baker) = self.baker.get().and_then(Option::as_ref) else {
            return;
        };
        // The finished bakes, taken out from under the lock before anything
        // else is locked: the rule is the rule even for a channel (docs/14).
        let mut fresh: Vec<(u64, Option<FlareBakeData>)> = Vec::new();
        if let Ok(done) = baker.done.lock() {
            while let Ok(one) = done.try_recv() {
                fresh.push(one);
            }
        }
        if fresh.is_empty() {
            return;
        }
        for (key, data) in fresh {
            // A superseded key comes back with nothing: it is taken off the
            // in-flight list and nothing is parked for it.
            if let Some(data) = data {
                if let Ok(mut landed) = self.landed.lock() {
                    landed.push((key, data));
                }
            }
            if let Ok(mut flight) = self.in_flight.lock() {
                flight.remove(&key);
            }
            self.generation.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Upload and file everything the bake thread has finished. Called at the
    /// top of every [`Self::baked`], which is the only place that runs on the
    /// render thread with a device to hand.
    fn collect(&self, ctx: &GpuContext) {
        self.poll_landed();
        let parked: Vec<(u64, FlareBakeData)> = match self.landed.lock() {
            Ok(mut landed) => landed.drain(..).collect(),
            Err(_) => Vec::new(),
        };
        for (key, data) in parked {
            let built = Arc::new(upload_glass(ctx, data));
            if let Ok(mut cache) = self.cache.lock() {
                cache.insert(key, built);
            }
        }
    }

    /// Queue a bake by key without asking for a picture — see
    /// [`FxEngine::warm_flare_bake`]. Answers whether anything was queued.
    pub(super) fn warm(&self, key: u64, bake: &FlareBake) -> bool {
        let before = self.generation.load(Ordering::Relaxed);
        self.queue(key, bake);
        self.generation.load(Ordering::Relaxed) != before
    }

    /// Whether a bake is being made right now — so a frame drawn during it is
    /// showing a lens other than the one it names.
    pub(super) fn bake_pending(&self) -> bool {
        // Landed-but-not-uploaded is not pending: the upload is microseconds
        // inside the next frame, and it is that next frame the caller is
        // deciding whether to make.
        self.poll_landed();
        self.in_flight
            .lock()
            .map(|f| !f.is_empty())
            .unwrap_or(false)
    }

    /// The bake for this key, made here and now if it is not held — whatever
    /// the deferral policy. What the trace-debug path and any caller that
    /// needs *this* lens rather than a picture uses.
    fn baked_exact(&self, ctx: &GpuContext, op: &LensFlareOp, bake: &FlareBake) -> Arc<GpuBaked> {
        self.collect(ctx);
        let glass = self.glass_held(op.glass_key).unwrap_or_else(|| {
            let built = Arc::new(upload_glass(ctx, (bake.glass)()));
            match self.cache.lock() {
                Ok(mut cache) => cache.insert(op.glass_key, built),
                Err(_) => built,
            }
        });
        self.through_iris(ctx, op.glass_key, op, glass, bake)
    }

    /// Take the pooled scratch if it is free and big enough, else build one.
    /// The lock covers the take and nothing else — never an allocation, never
    /// an encode (docs/14 §4).
    fn take_scratch(
        &self,
        ctx: &GpuContext,
        ray_bytes: u64,
        window_bytes: u64,
        accum_bytes: u64,
    ) -> Scratch {
        let held = self.scratch.lock().ok().and_then(|mut s| s.take());
        match held {
            // Big enough and not wildly oversized: reuse as is. The upper
            // bound gives a frame that once ran at Ultra its memory back
            // when the quality goes down again, instead of holding the
            // peak for the session.
            Some(s)
                if s.ray_bytes >= ray_bytes
                    && s.window_bytes >= window_bytes
                    && s.accum_bytes >= accum_bytes
                    && s.ray_bytes <= ray_bytes.saturating_mul(4)
                    && s.accum_bytes <= accum_bytes.saturating_mul(4) =>
            {
                s
            }
            _ => Scratch {
                rays: scratch_buffer(ctx, "fx-lens-flare-rays", ray_bytes),
                found: scratch_buffer(ctx, "fx-lens-flare-found", window_bytes),
                windows: scratch_buffer(ctx, "fx-lens-flare-windows", window_bytes),
                accum: accum_buffer(ctx, accum_bytes),
                accum_bytes,
                ray_bytes,
                window_bytes,
            },
        }
    }

    pub(super) fn barrel_trace(&self, device: &wgpu::Device) -> &[wgpu::ComputePipeline; 2] {
        self.barrel.get_or_init(|| {
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("fx-lens-flare-barrel"),
                source: wgpu::ShaderSource::Wgsl(
                    concat!(
                        include_str!("../fx_lens_flare_light.wgsl"),
                        include_str!("../fx_lens_flare_trace.wgsl"),
                        include_str!("../fx_lens_flare_barrel.wgsl")
                    )
                    .into(),
                ),
            });
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("fx-lens-flare-barrel-pl"),
                bind_group_layouts: &[&self.trace_layout],
                push_constant_ranges: &[],
            });
            ["lean_barrel", "trace_barrel"].map(|entry| {
                device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some("fx-lens-flare-barrel"),
                    layout: Some(&layout),
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    cache: None,
                })
            })
        })
    }

    fn put_scratch(&self, scratch: Scratch) {
        if let Ok(mut slot) = self.scratch.lock() {
            if slot.is_none() {
                *slot = Some(scratch);
            }
        }
    }
}
