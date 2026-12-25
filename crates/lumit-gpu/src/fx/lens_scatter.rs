use crate::own_shader::OwnShaders as _;
use std::sync::{Mutex, OnceLock};

use crate::GpuContext;

use super::fft::{FftFx, GRID};
use super::lens_blur::{bind_layout, Slot};
use super::lens_scatter_map::MapOp;
use super::{work_texture, work_texture_as, FxEngine};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScatterLevelOp {
    pub res: u32,
    pub blur_x: [f32; 2],
    pub blur_y: [f32; 2],
    pub glow: [[f32; 4]; 2],
    pub filter: [f32; 2],
}

#[derive(Debug, Clone, PartialEq)]
pub struct LensScatterOp {
    pub stops: f32,
    pub threshold: f32,
    pub knee: f32,
    pub response: f32,
    pub weakest: bool,
    pub glow: f32,
    pub filter: f32,
    pub filter_tint: [f32; 3],
    pub fireflies: bool,
    pub scatter_only: bool,
    pub mix: f32,
    pub levels: Vec<ScatterLevelOp>,
    pub streaks: Option<StreakOp>,
    pub map: Option<MapOp>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StreakOp {
    pub lines: Vec<[f32; 2]>,
    pub mode: u32,
    pub squeeze: f32,
    pub passes: Vec<(f32, [f32; 5])>,
    pub across: i32,
    pub across_step: f32,
    pub across_sigma: f32,
    pub rainbow: f32,
    pub norm: f32,
    pub tint: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct Params {
    pub(super) wg1: [f32; 4],
    pub(super) wg2: [f32; 4],
    wf: [f32; 4],
    tint: [f32; 4],
    light: [f32; 4],
    amt: [f32; 4],
    flags: [u32; 4],
    pub(super) taps: [i32; 4],
    pub(super) dims: [i32; 4],
    slots: [i32; 4],
}

const MATTE: u32 = 1;
const KARIS: u32 = 2;
const EXTRA: u32 = 4;
const SCATTER_ONLY: u32 = 8;
const DOWN: u32 = 16;
const NO_COARSE: u32 = 32;
const NO_NEAR: u32 = 64;
const STREAK: u32 = 128;
const MAP: u32 = 256;
const WEAKEST: u32 = 512;
const MAX_RADIUS: f32 = 64.0;
const LEVEL: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const LINES: u32 = 10;
const BETWEEN: u32 = 11;

pub(super) type Pass = (
    wgpu::BindGroupLayout,
    wgpu::ComputePipeline,
    [u32; 2],
    Option<wgpu::Sampler>,
);

pub(super) struct LensScatterFx {
    bright: Pass,
    across: Pass,
    down: Pass,
    up: Pass,
    combine: Pass,
    streak: Pass,
    pub(super) map_seed: Pass,
    pub(super) map_place: Pass,
    pub(super) fft: FftFx,
    pub(super) natives: Mutex<Vec<(u64, wgpu::Texture)>>,
    pub(super) spectra: Mutex<Vec<(u64, wgpu::Texture, lumit_budget::Reservation)>>,
}

pub(super) type LazyLensScatter = OnceLock<LensScatterFx>;

impl LensScatterFx {
    pub(super) fn new(ctx: &GpuContext) -> Self {
        let device = &ctx.device;
        let module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("fx-lens-scatter"),
            source: wgpu::ShaderSource::Wgsl(
                super::at_depth(ctx.working(), include_str!("../fx_lens_scatter.wgsl")).into(),
            ),
        });
        let compute = |entry: &str, slots: &[(u32, Slot)]| {
            let group = if entry == "ls_h" { [64, 1] } else { [8, 8] };
            let bgl = bind_layout(device, entry, slots, wgpu::ShaderStages::COMPUTE);
            let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(entry),
                bind_group_layouts: &[&bgl],
                push_constant_ranges: &[],
            });
            let pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&pl),
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            });
            let between = slots.iter().any(|(b, _)| *b == BETWEEN).then(|| {
                device.create_sampler(&wgpu::SamplerDescriptor {
                    label: Some(entry),
                    mag_filter: wgpu::FilterMode::Linear,
                    min_filter: wgpu::FilterMode::Linear,
                    ..Default::default()
                })
            });
            (bgl, pipe, group, between)
        };
        use Slot::{Filtered, Smooth, Store, Tex, Uniform};
        Self {
            bright: compute(
                "ls_bright",
                &[(0, Tex), (4, Tex), (5, Store(LEVEL)), (3, Uniform)],
            ),
            across: compute(
                "ls_h",
                &[(0, Tex), (5, Store(LEVEL)), (6, Store(LEVEL)), (3, Uniform)],
            ),
            down: compute(
                "ls_v",
                &[
                    (0, Tex),
                    (1, Tex),
                    (5, Store(LEVEL)),
                    (6, Store(LEVEL)),
                    (3, Uniform),
                ],
            ),
            up: compute(
                "ls_up",
                &[(0, Tex), (1, Tex), (5, Store(LEVEL)), (3, Uniform)],
            ),
            combine: compute(
                "ls_combine",
                &[
                    (0, Tex),
                    (1, Tex),
                    (4, Tex),
                    (7, Tex),
                    (8, Tex),
                    (2, Store(ctx.working())),
                    (3, Uniform),
                ],
            ),
            streak: compute(
                "ls_streak",
                &[
                    (LINES, Filtered),
                    (BETWEEN, Smooth),
                    (1, Tex),
                    (5, Store(LEVEL)),
                    (3, Uniform),
                ],
            ),
            map_seed: compute(
                "ls_map_seed",
                &[(0, Tex), (4, Tex), (9, Store(GRID)), (3, Uniform)],
            ),
            map_place: compute("ls_map_place", &[(0, Tex), (9, Store(GRID)), (3, Uniform)]),
            fft: FftFx::new(ctx),
            natives: Mutex::new(Vec::new()),
            spectra: Mutex::new(Vec::new()),
        }
    }
}

pub(super) struct Uniforms {
    buf: wgpu::Buffer,
    stride: u64,
}

impl Uniforms {
    pub(super) fn new(ctx: &GpuContext, all: &[Params]) -> Self {
        use wgpu::util::DeviceExt;
        let size = std::mem::size_of::<Params>();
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
                label: Some("fx-lens-scatter-params"),
                contents: &bytes,
                usage: wgpu::BufferUsages::UNIFORM,
            });
        Self {
            buf,
            stride: stride as u64,
        }
    }

    pub(super) fn run(
        &self,
        ctx: &GpuContext,
        pass: &Pass,
        bound: &[(u32, &wgpu::Texture)],
        index: usize,
        w: u32,
        h: u32,
    ) {
        let views: Vec<_> = bound
            .iter()
            .map(|(b, t)| (*b, t.create_view(&Default::default())))
            .collect();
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
                buffer: &self.buf,
                offset: index as u64 * self.stride,
                size: wgpu::BufferSize::new(std::mem::size_of::<Params>() as u64),
            }),
        });
        entries.extend(pass.3.as_ref().map(|between| wgpu::BindGroupEntry {
            binding: BETWEEN,
            resource: wgpu::BindingResource::Sampler(between),
        }));
        let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-lens-scatter"),
            layout: &pass.0,
            entries: &entries,
        });
        let mut enc = ctx.encoder("fx-lens-scatter");
        let mut cpass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("fx-lens-scatter"),
            timestamp_writes: None,
        });
        cpass.set_pipeline(&pass.1);
        cpass.set_bind_group(0, &group, &[]);
        cpass.dispatch_workgroups(w.div_ceil(pass.2[0]), h.div_ceil(pass.2[1]), 1);
    }
}

fn taps(sigma: f32) -> i32 {
    (3.0 * sigma).ceil().clamp(0.0, MAX_RADIUS) as i32
}

fn blur_params(base: Params, sigmas: [f32; 2]) -> Params {
    let mut p = base;
    p.wf[2] = sigmas[0];
    p.wf[3] = sigmas[1];
    p.taps[0] = taps(sigmas[0]);
    p.taps[1] = taps(sigmas[1]);
    p
}

impl FxEngine {
    #[allow(clippy::too_many_arguments)]
    pub fn lens_scatter(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        matte: Option<&wgpu::Texture>,
        map_layer: Option<&wgpu::Texture>,
        op: &LensScatterOp,
    ) -> wgpu::Texture {
        let fx = self.lens_scatter.get_or_init(|| LensScatterFx::new(ctx));
        let parts: Vec<u32> = [(op.glow != 0.0, 0), (op.filter != 0.0, 1)]
            .into_iter()
            .filter_map(|(on, part)| on.then_some(part))
            .collect();
        let halves = if op.levels.is_empty() {
            0
        } else {
            parts.len() as u32
        };
        let mut bits = 0;
        if matte.is_some() {
            bits |= MATTE;
        }
        if op.scatter_only {
            bits |= SCATTER_ONLY;
        }
        if op.weakest {
            bits |= WEAKEST;
        }
        let mut base: Params = bytemuck::Zeroable::zeroed();
        base.light = [op.stops, op.threshold, op.knee, op.response];
        base.amt = [op.glow, op.filter, op.mix, 0.0];
        base.tint = [op.filter_tint[0], op.filter_tint[1], op.filter_tint[2], 0.0];
        base.flags = [halves, parts.first().copied().unwrap_or(0), 0, bits];
        let matte_tex = matte.unwrap_or(src);
        let out = work_texture(ctx, w, h, "fx-lens-scatter-out");
        let mut combine = base;
        combine.dims = [w.div_ceil(2) as i32, h.div_ceil(2) as i32, 0, 0];
        let acc = if halves > 0 {
            let (acc, origin) = self.lens_scatter_pyramid(ctx, fx, src, matte_tex, w, h, op, base);
            combine.slots = [0, 0, origin[0], origin[1]];
            Some(acc)
        } else {
            None
        };
        let streak = op.streaks.as_ref().map(|s| {
            combine.flags[3] |= STREAK;
            combine.wg1 = [s.tint[0], s.tint[1], s.tint[2], 1.0];
            lens_scatter_streaks(ctx, fx, src, matte_tex, w, h, op.fireflies, base, s)
        });
        let map = op.map.as_ref().and_then(|m| {
            let out =
                super::lens_scatter_map::lens_map(ctx, fx, src, matte_tex, map_layer, base, m)?;
            combine.flags[3] |= MAP;
            combine.wg2 = [m.amount, m.q as f32, 0.0, 0.0];
            combine.taps = [m.iw as i32, m.ih as i32, 0, 0];
            Some(out)
        });
        let u = Uniforms::new(ctx, &[combine]);
        u.run(
            ctx,
            &fx.combine,
            &[
                (0, src),
                (1, acc.as_ref().unwrap_or(src)),
                (4, matte_tex),
                (7, streak.as_ref().unwrap_or(src)),
                (8, map.as_ref().unwrap_or(src)),
                (2, &out),
            ],
            0,
            w,
            h,
        );
        for t in acc.into_iter().chain(streak).chain(map) {
            ctx.recycle(t);
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn lens_scatter_pyramid(
        &self,
        ctx: &GpuContext,
        fx: &LensScatterFx,
        src: &wgpu::Texture,
        matte: &wgpu::Texture,
        w: u32,
        h: u32,
        op: &LensScatterOp,
        base: Params,
    ) -> (wgpu::Texture, [i32; 2]) {
        let halves = base.flags[0];
        let n = op.levels.len();
        let (w1, h1) = (w.div_ceil(2), h.div_ceil(2));
        let size_at =
            |res: u32| (1..res.max(1)).fold((w1, h1), |(a, b), _| (a.div_ceil(2), b.div_ceil(2)));
        let res: Vec<u32> = op.levels.iter().map(|l| l.res.max(1)).collect();
        let size: Vec<(u32, u32)> = res.iter().map(|r| size_at(*r)).collect();
        let mut slot = vec![[0i32; 2]; n];
        let top = size.first().copied().unwrap_or((w1, h1));
        let (mut x, mut y, mut row_h, mut atlas_w) = (0u32, top.1, 0u32, halves * top.0);
        for l in 1..n {
            let (lw, lh) = size[l];
            if x > 0 && x + halves * lw > atlas_w {
                (x, y, row_h) = (0, y + row_h, 0);
            }
            slot[l] = [x as i32, y as i32];
            x += halves * lw;
            row_h = row_h.max(lh);
            atlas_w = atlas_w.max(x);
        }
        let atlas_h = y + row_h;
        let mut groups: Vec<Vec<usize>> = Vec::new();
        for l in 0..n {
            match groups.last_mut() {
                Some(g) if g.first().is_some_and(|&f| res[f] == res[l]) => g.push(l),
                _ => groups.push(vec![l]),
            }
        }
        let dims = |i: (u32, u32), o: (u32, u32)| [i.0 as i32, i.1 as i32, o.0 as i32, o.1 as i32];
        let mut all = Vec::with_capacity(3 * n + 1);
        let mut bright = base;
        bright.dims = dims((w1, h1), (w1, h1));
        if op.fireflies {
            bright.flags[3] |= KARIS;
        }
        all.push(bright);
        for (l, lv) in op.levels.iter().enumerate() {
            let (from, prior) = if l > 0 {
                (size[l - 1], res[l - 1])
            } else {
                ((w1, h1), 1)
            };
            let mut across = blur_params(base, lv.blur_x);
            across.dims = dims(from, size[l]);
            if res[l] > prior {
                across.flags[3] |= DOWN;
            }
            let mut down = blur_params(base, lv.blur_y);
            down.dims = dims(size[l], size[l]);
            down.slots = [slot[l][0], slot[l][1], 0, 0];
            down.wg1 = lv.glow[0];
            down.wg2 = lv.glow[1];
            down.wf[0] = lv.filter[0];
            down.wf[1] = lv.filter[1];
            all.push(across);
            all.push(down);
        }
        let mut steps = Vec::new();
        for (k, g) in groups.iter().enumerate().rev() {
            let coarse = groups.get(k + 1);
            if coarse.is_none() && g.len() == 1 {
                continue;
            }
            let (Some(&last), Some(&first)) = (g.last(), g.first()) else {
                continue;
            };
            let mut up = base;
            let from = coarse.and_then(|c| c.first()).map_or((0, 0), |&c| size[c]);
            up.dims = dims(from, size[last]);
            let read = match (coarse, steps.is_empty()) {
                (Some(c), true) => c.last().map_or([0, 0], |&c| slot[c]),
                _ => [0, 0],
            };
            up.slots = [slot[last][0], slot[last][1], read[0], read[1]];
            if g.len() > 1 {
                up.flags[3] |= EXTRA;
                up.taps = [slot[first][0], slot[first][1], 0, 0];
            }
            if coarse.is_none() {
                up.flags[3] |= NO_COARSE;
            }
            steps.push((size[last], all.len(), false));
            all.push(up);
        }
        if let Some(fine) = groups
            .first()
            .and_then(|g| g.last())
            .filter(|&&f| res[f] > 1)
        {
            let mut up = base;
            up.dims = dims(size[*fine], (w1, h1));
            let read = if steps.is_empty() {
                slot[*fine]
            } else {
                [0, 0]
            };
            up.slots = [0, 0, read[0], read[1]];
            up.flags[3] |= NO_NEAR;
            steps.push(((w1, h1), all.len(), true));
            all.push(up);
        }
        let u = Uniforms::new(ctx, &all);
        let level = |(lw, lh): (u32, u32)| {
            work_texture_as(ctx, halves * lw, lh, LEVEL, "fx-lens-scatter-level")
        };
        let (g, h1t, h2t) = (level((w1, h1)), level(top), level(top));
        let nears = work_texture_as(ctx, atlas_w, atlas_h, LEVEL, "fx-lens-scatter-nears");
        u.run(
            ctx,
            &fx.bright,
            &[(0, src), (4, matte), (5, &g)],
            0,
            halves * w1,
            h1,
        );
        for (l, &(lw, lh)) in size.iter().enumerate() {
            u.run(
                ctx,
                &fx.across,
                &[(0, &g), (5, &h1t), (6, &h2t)],
                1 + 2 * l,
                halves * lw,
                lh,
            );
            u.run(
                ctx,
                &fx.down,
                &[(0, &h1t), (1, &h2t), (5, &g), (6, &nears)],
                2 + 2 * l,
                halves * lw,
                lh,
            );
        }
        let mut whole = Some(g);
        let (mut from, mut spare) = (None::<wgpu::Texture>, vec![h2t, h1t]);
        for ((lw, lh), index, into_whole) in steps {
            let to = match (into_whole, whole.take()) {
                (true, Some(t)) => t,
                (_, kept) => {
                    whole = kept;
                    spare.pop().unwrap_or_else(|| level(top))
                }
            };
            u.run(
                ctx,
                &fx.up,
                &[(0, from.as_ref().unwrap_or(&nears)), (1, &nears), (5, &to)],
                index,
                halves * lw,
                lh,
            );
            if let Some(old) = from.replace(to) {
                spare.push(old);
            }
        }
        for t in spare.into_iter().chain(whole) {
            ctx.recycle(t);
        }
        match from {
            Some(acc) => {
                ctx.recycle(nears);
                (acc, [0, 0])
            }
            None => (nears, [0, 0]),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn lens_scatter_streaks(
    ctx: &GpuContext,
    fx: &LensScatterFx,
    src: &wgpu::Texture,
    matte: &wgpu::Texture,
    w: u32,
    h: u32,
    fireflies: bool,
    base: Params,
    s: &StreakOp,
) -> wgpu::Texture {
    let (w1, h1) = (w.div_ceil(2), h.div_ceil(2));
    let (iw, ih) = (w1 as i32, h1 as i32);
    let mut seed = base;
    seed.flags = [1, 0, 0, base.flags[3] | if fireflies { KARIS } else { 0 }];
    seed.dims = [iw, ih, iw, ih];
    let mut all = vec![seed];
    let last = s.passes.len().saturating_sub(1);
    let apart = s.mode == 0 && s.across >= 2;
    for (i, line) in s.lines.iter().enumerate() {
        if apart {
            let mut q: Params = bytemuck::Zeroable::zeroed();
            q.dims = [iw, ih, 2, 0];
            q.wg1 = [line[0], line[1], s.squeeze, 0.0];
            q.tint = [s.across as f32, s.across_step, s.across_sigma, 1.0];
            all.push(q);
        }
        for (k, (step, weights)) in s.passes.iter().enumerate() {
            let mut q: Params = bytemuck::Zeroable::zeroed();
            q.dims = [iw, ih, i32::from(k == last), i32::from(i == 0)];
            q.wg1 = [line[0], line[1], s.squeeze, s.mode as f32];
            q.wf = [weights[0], weights[1], weights[2], weights[3]];
            q.wg2 = [*step, s.rainbow, s.norm, weights[4]];
            q.tint = [
                if apart { 0.0 } else { s.across as f32 },
                s.across_step,
                s.across_sigma,
                if k == 0 { 1.0 } else { 0.0 },
            ];
            all.push(q);
        }
    }
    let u = Uniforms::new(ctx, &all);
    let seed_t = work_texture_as(ctx, w1, h1, LEVEL, "fx-lens-scatter-streak-seed");
    u.run(
        ctx,
        &fx.bright,
        &[(0, src), (4, matte), (5, &seed_t)],
        0,
        w1,
        h1,
    );
    let mut index = 1;
    let mut acc: Option<wgpu::Texture> = None;
    let mut spare: Vec<wgpu::Texture> = Vec::new();
    for _ in &s.lines {
        let thick = apart.then(|| {
            let out = work_texture_as(ctx, w1, h1, LEVEL, "fx-lens-scatter-streak-across");
            u.run(
                ctx,
                &fx.streak,
                &[(LINES, &seed_t), (1, &seed_t), (5, &out)],
                index,
                w1,
                h1,
            );
            index += 1;
            out
        });
        let mut cur: Option<wgpu::Texture> = None;
        for k in 0..=last {
            let input = cur.as_ref().or(thick.as_ref()).unwrap_or(&seed_t);
            if k == last {
                let out = work_texture_as(ctx, w1, h1, LEVEL, "fx-lens-scatter-streak");
                let prior = acc.as_ref().unwrap_or(&seed_t);
                u.run(
                    ctx,
                    &fx.streak,
                    &[(LINES, input), (1, prior), (5, &out)],
                    index,
                    w1,
                    h1,
                );
                if let Some(old) = acc.replace(out) {
                    ctx.recycle(old);
                }
            } else {
                let out = spare.pop().unwrap_or_else(|| {
                    work_texture_as(ctx, 2 * w1, h1, LEVEL, "fx-lens-scatter-streak-sides")
                });
                u.run(
                    ctx,
                    &fx.streak,
                    &[(LINES, input), (1, &seed_t), (5, &out)],
                    index,
                    2 * w1,
                    h1,
                );
                if let Some(old) = cur.replace(out) {
                    spare.push(old);
                }
            }
            index += 1;
        }
        spare.extend(cur);
        if let Some(thick) = thick {
            ctx.recycle(thick);
        }
    }
    for t in spare {
        ctx.recycle(t);
    }
    match acc {
        Some(acc) => {
            ctx.recycle(seed_t);
            acc
        }
        None => seed_t,
    }
}
