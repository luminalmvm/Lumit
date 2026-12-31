use super::map::CloudMap;
use super::{
    bake_key, entry, field_entries, sampled, shader_source, written, CloudFx, GpuCloud, GpuGas,
    Noise,
};
use crate::fx::environment::{self, EnvironmentLight, EnvironmentMaps};
use crate::fx::FxEngine;
use crate::own_shader::OwnShaders as _;
use crate::pace::Pace;
use crate::pipeline_cache::DevicePipelines as _;
use crate::GpuContext;
use bytemuck::Zeroable;
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub(super) const CELLS: [u32; 2] = [128, 32];
const PLANES: u32 = 5;
const PATHS: u32 = 256;
const PATHS_PER_RUN: u32 = 8;
const SECONDS_PER_FRAME: f32 = 0.5;
const REACH: u32 = 8;
const FINE: u32 = 4;
const TABLE: usize = 65_536;

pub(super) struct Kept {
    key: Vec<u8>,
    env: Option<Arc<EnvironmentMaps>>,
    texture: wgpu::Texture,
    attempt: u64,
    _held: Option<lumit_budget::Reservation>,
}

pub(super) struct Running {
    key: Vec<u8>,
    env: Option<Arc<EnvironmentMaps>>,
    work: Option<Work>,
}

pub(super) struct Work {
    texture: wgpu::Texture,
    run: wgpu::Buffer,
    group: wgpu::BindGroup,
    paths: u32,
    sweep: u32,
    slice: u32,
    pace: Pace,
    kept_held: Option<lumit_budget::Reservation>,
    _work_held: Option<lumit_budget::Reservation>,
}

struct Stopped;

pub(super) struct Bake {
    layout: wgpu::BindGroupLayout,
    fine: wgpu::ComputePipeline,
    occupy: wgpu::ComputePipeline,
    need: wgpu::ComputePipeline,
    reach: wgpu::ComputePipeline,
    trace: wgpu::ComputePipeline,
    resolve: wgpu::ComputePipeline,
    table: wgpu::Buffer,
}

pub(super) fn storage(read_only: bool) -> wgpu::BindingType {
    wgpu::BindingType::Buffer {
        ty: wgpu::BufferBindingType::Storage { read_only },
        has_dynamic_offset: false,
        min_binding_size: None,
    }
}

fn draine_table() -> Vec<f32> {
    const STEPS: usize = 500_001;
    let d = 10.0f64;
    let g = (-2.20679 / (d + 3.91029) - 0.428934).exp();
    let a = (3.62489 - 8.29288 / (d + 5.52825)).exp();
    let dt = std::f64::consts::PI / (STEPS - 1) as f64;
    let weight = |k: usize| {
        let t = k as f64 * dt;
        let c = t.cos();
        t.sin() * (1.0 - g * g) * (1.0 + a * c * c)
            / ((1.0 + a * (1.0 + 2.0 * g * g) / 3.0) * (1.0 + g * g - 2.0 * g * c).powf(1.5))
            / 2.0
    };
    let mut cdf = Vec::with_capacity(STEPS);
    let mut sum = 0.0;
    let mut before = weight(0);
    cdf.push(0.0);
    for k in 1..STEPS {
        let now = weight(k);
        sum += 0.5 * (before + now) * dt;
        cdf.push(sum);
        before = now;
    }
    let total = sum.max(f64::MIN_POSITIVE);
    let mut k = 1;
    (0..TABLE)
        .map(|j| {
            let u = j as f64 / (TABLE - 1) as f64;
            while k < STEPS - 1 && cdf[k] / total < u {
                k += 1;
            }
            let (lo, hi) = (cdf[k - 1] / total, cdf[k] / total);
            let f = if hi > lo {
                ((u - lo) / (hi - lo)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let (c0, c1) = (((k - 1) as f64 * dt).cos(), (k as f64 * dt).cos());
            (c0 + f * (c1 - c0)) as f32
        })
        .collect()
}

impl Bake {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        use wgpu::TextureViewDimension as D;
        let comp = wgpu::ShaderStages::COMPUTE;
        let mut entries = field_entries(comp);
        entries.extend((5..=8).map(|b| entry(b, comp, sampled(D::D3))));
        entries.extend(environment::layout(9, comp));
        entries.push(entry(21, comp, storage(false)));
        entries.push(entry(22, comp, storage(false)));
        entries.push(entry(23, comp, storage(true)));
        entries.push(entry(
            24,
            comp,
            wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
        ));
        entries.push(entry(25, comp, written(D::D3)));
        entries.push(entry(26, comp, storage(false)));
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cloud-cache"),
            entries: &entries,
        });
        let source = shader_source("", include_str!("../../cloud_cache_bake.wgsl"))
            .replace("@group(1)", "@group(0)");
        let module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("cloud-cache"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cloud-cache"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let make = |e: &str| {
            device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(e),
                layout: Some(&pl),
                module: &module,
                entry_point: Some(e),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let table = wgpu::util::DeviceExt::create_buffer_init(
            device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("cloud-cache-turns"),
                contents: bytemuck::cast_slice(&draine_table()),
                usage: wgpu::BufferUsages::STORAGE,
            },
        );
        Self {
            fine: make("gas_cache_fine"),
            occupy: make("gas_cache_occupy"),
            need: make("gas_cache_need"),
            reach: make("gas_cache_reach"),
            trace: make("gas_cache_trace"),
            resolve: make("gas_cache_resolve"),
            layout,
            table,
        }
    }
}

fn cache_key(
    cloud: &GpuCloud,
    map: Option<&CloudMap>,
    environment: Option<&EnvironmentLight>,
) -> Vec<u8> {
    let mut key = bake_key(cloud, map);
    key.extend(PATHS.to_le_bytes());
    if let Some(e) = environment {
        key.extend(e.turn.iter().flatten().flat_map(|v| v.to_le_bytes()));
    }
    key
}

fn same_env(a: Option<&Arc<EnvironmentMaps>>, b: Option<&Arc<EnvironmentMaps>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
}

fn held(ctx: &GpuContext, bytes: u64) -> Option<lumit_budget::Reservation> {
    let held = ctx.ledger().reserve(lumit_budget::Tier::Vram, bytes).ok();
    if held.is_none() {
        ctx.charge_vram(bytes);
    }
    held
}

fn cache_texture(
    ctx: &GpuContext,
    label: &str,
    height: u32,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: CELLS[0],
            height,
            depth_or_array_layers: CELLS[0],
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | usage,
        view_formats: &[],
    })
}

fn texture_entry(binding: u32, view: &wgpu::TextureView) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: wgpu::BindingResource::TextureView(view),
    }
}

fn cache_bytes(planes: u32) -> u64 {
    crate::texture_bytes(
        wgpu::TextureFormat::Rgba16Float,
        CELLS[0],
        CELLS[1] * planes,
    ) * u64::from(CELLS[0])
}

fn dispatch(
    ctx: &GpuContext,
    work: &Work,
    passes: &[(&wgpu::ComputePipeline, [u32; 3])],
    at: [u32; 4],
) {
    ctx.queue
        .write_buffer(&work.run, 0, bytemuck::cast_slice(&at));
    {
        let mut encoder = ctx.encoder("cloud-cache");
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("cloud-cache"),
            timestamp_writes: None,
        });
        pass.set_bind_group(0, &work.group, &[]);
        for (pipeline, [x, y, z]) in passes {
            pass.set_pipeline(pipeline);
            pass.dispatch_workgroups(*x, *y, *z);
        }
    }
}

fn whole() -> [u32; 3] {
    [
        CELLS[0].div_ceil(4),
        CELLS[1].div_ceil(4),
        CELLS[0].div_ceil(4),
    ]
}

fn sliced(units: u64, each: u64, left: u32) -> u32 {
    let most = (units / each.max(1)).min(u64::from(left)) as u32;
    (most / 4 * 4).clamp(4, left.max(4))
}

fn advance(
    ctx: &GpuContext,
    bake: &Bake,
    work: &mut Work,
    most: Option<f32>,
    stop: &dyn Fn() -> bool,
    report: &dyn Fn(f32),
) -> Result<bool, Stopped> {
    let began = web_time::Instant::now();
    let deep = CELLS[0];
    let mut run = work.pace.run();
    while work.paths < PATHS {
        if most.is_some_and(|m| began.elapsed().as_secs_f32() >= m) {
            return Ok(false);
        }
        if stop() {
            return Err(Stopped);
        }
        let swept = work.slice as f32 / deep as f32 * work.sweep as f32;
        report((work.paths as f32 + swept) / PATHS as f32);
        if work.slice == 0 {
            let whole = (run.next() / u64::from(deep)).clamp(1, u64::from(PATHS_PER_RUN)) as u32;
            work.sweep = (1 << whole.ilog2()).min(PATHS - work.paths);
        }
        let slices = sliced(run.next(), u64::from(work.sweep), deep - work.slice);
        let size = [
            CELLS[0].div_ceil(4),
            CELLS[1].div_ceil(4),
            slices.div_ceil(4),
        ];
        let at = [work.paths, work.sweep, work.slice, slices];
        run.timed(ctx, u64::from(work.sweep) * u64::from(slices), || {
            dispatch(ctx, work, &[(&bake.trace, size)], at);
        });
        work.slice += slices;
        if work.slice >= deep {
            work.slice = 0;
            work.paths += work.sweep;
        }
    }
    dispatch(ctx, work, &[(&bake.resolve, whole())], [PATHS, 0, 0, 0]);
    ctx.flush();
    report(1.0);
    Ok(true)
}

impl FxEngine {
    fn stand_in(
        &self,
        keys: &[Vec<u8>],
        maps: Option<&Arc<EnvironmentMaps>>,
        found: &mut [Option<wgpu::Texture>],
    ) {
        let Ok(kept) = self.cloud.caches.lock() else {
            return;
        };
        for (key, slot) in keys.iter().zip(found) {
            if slot.is_none() {
                *slot = kept
                    .iter()
                    .filter(|k| k.key.len() == key.len() && same_env(k.env.as_ref(), maps))
                    .min_by_key(|k| k.key.iter().zip(key).filter(|(a, b)| a != b).count())
                    .map(|k| k.texture.clone());
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn cloud_caches(
        &self,
        ctx: &GpuContext,
        fx: &CloudFx,
        noise: &Noise,
        (bakes, mapped): (&[GpuCloud], &[Option<&CloudMap>]),
        unseen: &[bool],
        grids: &[wgpu::TextureView],
        environment: Option<&EnvironmentLight>,
        light: &super::CloudLight<'_>,
    ) -> Option<Vec<Option<wgpu::Texture>>> {
        let maps = environment.map(|e| &e.maps);
        let keys: Vec<Vec<u8>> = bakes
            .iter()
            .zip(mapped)
            .map(|(b, m)| cache_key(b, *m, environment))
            .collect();
        let attempt = self.cloud.attempt.load(Ordering::Relaxed);
        let mut found: Vec<Option<wgpu::Texture>> = match self.cloud.caches.lock() {
            Ok(mut kept) => keys
                .iter()
                .map(|key| {
                    let k = kept
                        .iter_mut()
                        .find(|k| &k.key == key && same_env(k.env.as_ref(), maps))?;
                    k.attempt = attempt;
                    Some(k.texture.clone())
                })
                .collect(),
            Err(_) => vec![None; keys.len()],
        };
        let super::CloudLight::Final { stop, report } = light else {
            self.stand_in(&keys, maps, &mut found);
            return Some(found);
        };
        let count = bakes.len();
        let deferred = self.cloud.deferred.load(Ordering::Relaxed);
        let in_turns = !deferred && self.cloud.in_turns.load(Ordering::Relaxed);
        let mut running = self.cloud.running.lock().ok().and_then(|mut r| r.take());
        for k in 0..count {
            if found[k].is_some() || unseen[k] {
                continue;
            }
            let mine = running
                .as_ref()
                .is_some_and(|r| r.key == keys[k] && same_env(r.env.as_ref(), maps));
            if !mine {
                if deferred && running.as_ref().is_some_and(|r| keys.contains(&r.key)) {
                    continue;
                }
                running = Some(Running {
                    key: keys[k].clone(),
                    env: maps.cloned(),
                    work: None,
                });
                if deferred {
                    continue;
                }
            }
            let Some(job) = running.as_mut() else {
                continue;
            };
            let work = match job.work.as_mut() {
                Some(work) => work,
                None => job.work.insert(self.cloud_cache_work(
                    ctx,
                    fx,
                    noise,
                    (&bakes[k], mapped[k]),
                    &grids[k],
                    environment,
                )),
            };
            let part = |f: f32| report((k as f32 + f) / count as f32);
            let most = (deferred || in_turns).then_some(SECONDS_PER_FRAME);
            match advance(ctx, &fx.cache, work, most, *stop, &part) {
                Ok(true) => {
                    if let Some(Running {
                        key,
                        env,
                        work: Some(work),
                    }) = running.take()
                    {
                        found[k] = Some(work.texture.clone());
                        if let Ok(mut kept) = self.cloud.caches.lock() {
                            kept.push(Kept {
                                key,
                                env,
                                texture: work.texture,
                                attempt,
                                _held: work.kept_held,
                            });
                        }
                    }
                }
                Ok(false) if !in_turns => {}
                unfinished => {
                    if unfinished.is_ok() {
                        crate::stop::cut_short(true);
                    }
                    if let Ok(mut slot) = self.cloud.running.lock() {
                        *slot = running;
                    }
                    return None;
                }
            }
        }
        if let Ok(mut slot) = self.cloud.running.lock() {
            *slot = running;
        }
        if let Ok(mut kept) = self.cloud.caches.lock() {
            super::trim(&mut kept, |k| {
                let used = keys.contains(&k.key) && same_env(k.env.as_ref(), maps);
                let again = in_turns && k.attempt + 1 >= attempt;
                (used || again, cache_bytes(PLANES))
            });
        }
        if found.iter().zip(unseen).any(|(f, u)| f.is_none() && !u) {
            self.stand_in(&keys, maps, &mut found);
            self.cloud.substitutions.fetch_add(1, Ordering::Relaxed);
            self.cloud.generation.fetch_add(1, Ordering::Relaxed);
        }
        Some(found)
    }

    pub(super) fn cloud_cache_view(
        &self,
        ctx: &GpuContext,
        made: &[Option<wgpu::Texture>],
    ) -> Option<wgpu::TextureView> {
        if let [one] = made {
            return one.as_ref().map(|t| t.create_view(&Default::default()));
        }
        if made.iter().all(Option::is_none) {
            return None;
        }
        let height = CELLS[1] * PLANES;
        ctx.charge_vram(cache_bytes(PLANES) * made.len() as u64);
        let joined = cache_texture(
            ctx,
            "cloud-cache-joined",
            height * made.len() as u32,
            wgpu::TextureUsages::COPY_DST,
        );
        let mut encoder = ctx.encoder("cloud-cache-joined");
        for (k, t) in made.iter().enumerate() {
            let Some(t) = t else {
                continue;
            };
            encoder.copy_texture_to_texture(
                t.as_image_copy(),
                wgpu::TexelCopyTextureInfo {
                    texture: &joined,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: height * k as u32,
                        z: 0,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                t.size(),
            );
        }
        drop(encoder);
        Some(joined.create_view(&Default::default()))
    }

    fn cloud_cache_work(
        &self,
        ctx: &GpuContext,
        fx: &CloudFx,
        noise: &Noise,
        (cloud, map): (&GpuCloud, Option<&CloudMap>),
        grid: &wgpu::TextureView,
        environment: Option<&EnvironmentLight>,
    ) -> Work {
        let [nx, ny] = CELLS;
        let cells = u64::from(nx) * u64::from(ny) * u64::from(nx);
        let kept_held = held(ctx, cache_bytes(PLANES));
        let fine = cells * u64::from(FINE.pow(3));
        let work_held = held(ctx, cells * 92 + fine);
        let texture = cache_texture(
            ctx,
            "cloud-cache",
            ny * PLANES,
            wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
        );
        let view = texture.create_view(&Default::default());
        let buffer = |label: &str, size: u64, usage: wgpu::BufferUsages| {
            ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let acc = buffer("cloud-cache-sums", cells * 80, wgpu::BufferUsages::STORAGE);
        let occ = buffer("cloud-cache-cells", cells * 12, wgpu::BufferUsages::STORAGE);
        let fill = buffer("cloud-cache-fill", fine, wgpu::BufferUsages::STORAGE);
        let run = buffer(
            "cloud-cache-run",
            16,
            wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        );
        let mut one = GpuGas::zeroed();
        one.clouds[0] = *cloud;
        let uniform = wgpu::util::DeviceExt::create_buffer_init(
            &ctx.device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("cloud-cache"),
                contents: bytemuck::bytes_of(&one),
                usage: wgpu::BufferUsages::UNIFORM,
            },
        );
        let views = environment.map(|e| environment::Views::of(ctx, e));
        let env = views
            .as_ref()
            .unwrap_or(&fx.no_environment.views)
            .entries(9, &fx.no_environment);
        let mut entries = vec![
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            },
            texture_entry(1, &noise.shape),
            texture_entry(2, &noise.detail),
            texture_entry(3, &noise.weather),
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::Sampler(&fx.sampler),
            },
            texture_entry(5, grid),
            texture_entry(6, &fx.no_grid),
            texture_entry(7, &fx.no_grid),
            texture_entry(8, &fx.no_grid),
            wgpu::BindGroupEntry {
                binding: 16,
                resource: map.map_or(&fx.map.none, |m| &m.buffer).as_entire_binding(),
            },
        ];
        entries.extend(env);
        entries.extend([
            wgpu::BindGroupEntry {
                binding: 21,
                resource: acc.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 22,
                resource: occ.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 23,
                resource: fx.cache.table.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 24,
                resource: run.as_entire_binding(),
            },
            texture_entry(25, &view),
            wgpu::BindGroupEntry {
                binding: 26,
                resource: fill.as_entire_binding(),
            },
        ]);
        let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cloud-cache"),
            layout: &fx.cache.layout,
            entries: &entries,
        });
        let work = Work {
            texture,
            run,
            group,
            paths: 0,
            sweep: 1,
            slice: 0,
            pace: Pace::starting_at(4),
            kept_held,
            _work_held: work_held,
        };
        let bake = &fx.cache;
        let deep = CELLS[0] * FINE;
        let mut fine = fx.fine_pace.run();
        let mut z = 0;
        while z < deep {
            let slices = sliced(fine.next(), 1, deep - z);
            let size = [
                CELLS[0].div_ceil(4),
                (CELLS[1] * FINE).div_ceil(4),
                slices.div_ceil(4),
            ];
            fine.timed(ctx, u64::from(slices), || {
                dispatch(ctx, &work, &[(&bake.fine, size)], [0, 0, z, 0]);
            });
            z += slices;
        }
        let mut first = vec![(&bake.occupy, whole()), (&bake.need, whole())];
        first.extend((0..REACH).map(|_| (&bake.reach, whole())));
        dispatch(ctx, &work, &first, [0, 0, 0, REACH]);
        ctx.flush();
        work
    }
}
