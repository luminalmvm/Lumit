use std::sync::OnceLock;

use crate::GpuContext;

use super::{work_texture, FxEngine};

mod cover;
mod disc;

use cover::{cover, points, At, Cover};

const PLACES_PER_PASS: usize = 48;
const TAPS_PER_PASS: usize = 128;
const PAD_STEP: u32 = 32;
pub const LINE_MAX: usize = 500;

#[derive(Debug, Clone)]
pub struct MinimaxOp {
    pub radius: u32,
    pub along: Vec<[i32; 2]>,
    pub first_max: bool,
    pub second_max: Option<bool>,
    pub picked: [bool; 4],
    pub round: bool,
    pub keep_edges: bool,
    pub mix: f32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    offset: [i32; 2],
    max_on: u32,
    keep: u32,
    count: i32,
    begin: u32,
    none: f32,
    mix_amt: f32,
    picked: [f32; 4],
    reach: [i32; 2],
    _pad: [i32; 2],
    along: [[i32; 4]; LINE_MAX / 2],
}

pub(super) struct MinimaxFx {
    prep: wgpu::ComputePipeline,
    grow: wgpu::ComputePipeline,
    ring: wgpu::ComputePipeline,
    finish: wgpu::ComputePipeline,
    line: wgpu::ComputePipeline,
}

pub(super) type LazyMinimax = OnceLock<MinimaxFx>;

impl MinimaxFx {
    pub(super) fn new(ctx: &GpuContext, layout: &wgpu::BindGroupLayout) -> Self {
        let module = ctx.effect_shader("fx-minimax", include_str!("../fx_minimax.wgsl"));
        let pl = ctx.effect_layout("fx-minimax", &[layout]);
        let pipeline = |entry: &str| ctx.compute_pipeline(entry, Some(&pl), &module, entry);
        Self {
            prep: pipeline("sp_prep"),
            grow: pipeline("sp_grow"),
            ring: pipeline("sp_ring"),
            finish: pipeline("sp_finish"),
            line: pipeline("sp_line"),
        }
    }
}

struct Line {
    cover: Cover,
    pad: u32,
    size: [u32; 2],
}

impl Line {
    fn over(ctx: &GpuContext, along: &[At], w: u32, h: u32) -> Self {
        let cover = cover(along);
        let reach = cover.pieces.iter().flat_map(|p| reach_of(&p.taps)).max();
        let pad = (reach.unwrap_or(0) as u32).next_multiple_of(PAD_STEP);
        let line = Self {
            cover,
            pad,
            size: [w, h],
        };
        if w.max(h) + 2 * pad <= ctx.device.limits().max_texture_dimension_2d {
            return line;
        }
        Self {
            cover: Cover {
                pieces: Vec::new(),
                loose: points(along),
            },
            ..line
        }
    }

    fn widest(
        &self,
        ctx: &GpuContext,
        pipe: &wgpu::ComputePipeline,
        src: &wgpu::Texture,
        base: Params,
        run: &impl Fn(
            &wgpu::ComputePipeline,
            &wgpu::Texture,
            &wgpu::Texture,
            Params,
            [u32; 2],
        ) -> wgpu::Texture,
    ) -> wgpu::Texture {
        let far = match src.format() {
            wgpu::TextureFormat::Rgba32Float => f32::MAX,
            _ => 65504.0,
        };
        let none = if base.max_on == 1 { -far } else { far };
        let pad = self.pad as i32;
        let mut found: Option<wgpu::Texture> = None;
        let mut reach = |from: &wgpu::Texture, start: i32, taps: &[At]| {
            for taps in taps.chunks(TAPS_PER_PASS) {
                let next = run(
                    pipe,
                    from,
                    found.as_ref().unwrap_or(src),
                    Params {
                        offset: [start; 2],
                        count: taps.len() as i32,
                        begin: 1,
                        reach: reach_of(taps),
                        along: listed(taps),
                        ..base
                    },
                    self.size,
                );
                if taps.len() == TAPS_PER_PASS {
                    ctx.flush();
                }
                if let Some(old) = found.replace(next) {
                    ctx.recycle(old);
                }
            }
        };
        for piece in &self.cover.pieces {
            let one = run(
                pipe,
                src,
                src,
                Params {
                    offset: [-pad; 2],
                    count: piece.taps.len() as i32,
                    none,
                    reach: reach_of(&piece.taps),
                    along: listed(&piece.taps),
                    ..base
                },
                self.size.map(|n| n + 2 * self.pad),
            );
            reach(&one, pad, &piece.laid);
            ctx.recycle(one);
        }
        reach(src, 0, &self.cover.loose);
        found.unwrap_or_else(|| src.clone())
    }
}

fn reach_of(taps: &[At]) -> At {
    let most = |axis: usize| taps.iter().map(|at| at[axis].abs()).max().unwrap_or(0);
    [most(0), most(1)]
}

fn listed(taps: &[At]) -> [[i32; 4]; LINE_MAX / 2] {
    let mut along = [[0; 4]; LINE_MAX / 2];
    let fours = taps.len().next_multiple_of(4);
    let last = taps.last().copied();
    let padded = taps.iter().copied().chain(last.into_iter().cycle());
    for (i, [x, y]) in padded.take(fours.min(LINE_MAX)).enumerate() {
        along[i / 2][(i % 2) * 2] = x;
        along[i / 2][(i % 2) * 2 + 1] = y;
    }
    along
}

fn steps(radius: u32) -> Vec<u32> {
    let mut at = vec![0];
    let mut r = 0;
    while r < radius {
        r += (2 * r + 1).min(radius - r);
        at.push(r);
    }
    at
}

impl FxEngine {
    pub fn minimax(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        op: &MinimaxOp,
    ) -> wgpu::Texture {
        let fx = self
            .minimax
            .get_or_init(|| MinimaxFx::new(ctx, &self.layout));
        let mut base: Params = bytemuck::Zeroable::zeroed();
        base.keep = u32::from(op.keep_edges);
        base.picked = op.picked.map(|on| f32::from(u8::from(on)));
        base.mix_amt = op.mix;
        let sized = |pipe: &wgpu::ComputePipeline,
                     a: &wgpu::Texture,
                     b: &wgpu::Texture,
                     p: Params,
                     [w, h]: [u32; 2]| {
            let out = work_texture(ctx, w, h, "fx-minimax");
            self.dispatch(ctx, pipe, a, b, &out, w, h, bytemuck::bytes_of(&p));
            out
        };
        let run = |pipe: &wgpu::ComputePipeline, a: &wgpu::Texture, b: &wgpu::Texture, p| {
            sized(pipe, a, b, p, [w, h])
        };
        let line = Line::over(ctx, &op.along[..op.along.len().min(LINE_MAX)], w, h);
        let mut found = run(&fx.prep, src, src, base);
        for max in std::iter::once(op.first_max).chain(op.second_max) {
            let base = Params {
                max_on: u32::from(max),
                ..base
            };
            if op.radius > 0 {
                let next = if op.round {
                    self.minimax_round(ctx, fx, &found, op.radius, base, &run)
                } else {
                    minimax_square(ctx, fx, &found, op.radius, base, &run)
                };
                ctx.recycle(std::mem::replace(&mut found, next));
            }
            if !op.along.is_empty() {
                let next = line.widest(ctx, &fx.line, &found, base, &sized);
                ctx.recycle(std::mem::replace(&mut found, next));
            }
        }
        let out = run(&fx.finish, &found, src, base);
        ctx.recycle(found);
        out
    }

    fn minimax_round(
        &self,
        ctx: &GpuContext,
        fx: &MinimaxFx,
        src: &wgpu::Texture,
        radius: u32,
        base: Params,
        run: &impl Fn(&wgpu::ComputePipeline, &wgpu::Texture, &wgpu::Texture, Params) -> wgpu::Texture,
    ) -> wgpu::Texture {
        let mut held: Option<wgpu::Texture> = None;
        let mut found: Option<wgpu::Texture> = None;
        let mut half = 0;
        for level in disc::disc(radius) {
            while half < level.half {
                let step = (2 * half + 1).min(level.half - half);
                for offset in [[step, 0], [0, step]] {
                    let next = run(
                        &fx.grow,
                        held.as_ref().unwrap_or(src),
                        src,
                        Params {
                            offset,
                            reach: offset,
                            ..base
                        },
                    );
                    if let Some(old) = held.replace(next) {
                        ctx.recycle(old);
                    }
                }
                half += step;
            }
            for at in level.at.chunks(PLACES_PER_PASS) {
                let next = run(
                    &fx.ring,
                    held.as_ref().unwrap_or(src),
                    found.as_ref().unwrap_or(src),
                    Params {
                        count: at.len() as i32,
                        reach: reach_of(at),
                        along: listed(at),
                        ..base
                    },
                );
                if radius as usize > PLACES_PER_PASS {
                    ctx.flush();
                }
                if let Some(old) = found.replace(next) {
                    ctx.recycle(old);
                }
            }
        }
        if let Some(held) = held {
            ctx.recycle(held);
        }
        found.unwrap_or_else(|| run(&fx.grow, src, src, base))
    }
}

fn minimax_square(
    ctx: &GpuContext,
    fx: &MinimaxFx,
    src: &wgpu::Texture,
    radius: u32,
    base: Params,
    run: &impl Fn(&wgpu::ComputePipeline, &wgpu::Texture, &wgpu::Texture, Params) -> wgpu::Texture,
) -> wgpu::Texture {
    let at = steps(radius);
    let mut found: Option<wgpu::Texture> = None;
    for axis in [[1, 0], [0, 1]] {
        for pair in at.windows(2) {
            let d = (pair[1] - pair[0]) as i32;
            let out = run(
                &fx.grow,
                found.as_ref().unwrap_or(src),
                src,
                Params {
                    offset: [axis[0] * d, axis[1] * d],
                    reach: [axis[0] * d, axis[1] * d],
                    ..base
                },
            );
            if let Some(old) = found.replace(out) {
                ctx.recycle(old);
            }
        }
    }
    found.unwrap_or_else(|| run(&fx.grow, src, src, base))
}
