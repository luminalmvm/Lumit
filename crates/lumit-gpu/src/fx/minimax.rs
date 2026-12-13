use crate::pipeline_cache::DevicePipelines as _;
use std::sync::OnceLock;

use crate::GpuContext;

use super::{work_texture, FxEngine};

const ROWS_PER_PASS: u32 = 48;
const TAPS_PER_PASS: usize = 64;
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
    radius: i32,
    held: i32,
    from_dy: i32,
    to_dy: i32,
    picked: [f32; 4],
    mix_amt: f32,
    _pad: [f32; 3],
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
        let device = &ctx.device;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fx-minimax"),
            source: wgpu::ShaderSource::Wgsl(
                super::at_depth(ctx.working(), include_str!("../fx_minimax.wgsl")).into(),
            ),
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fx-minimax"),
            bind_group_layouts: &[layout],
            push_constant_ranges: &[],
        });
        let pipeline = |entry: &str| {
            device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&pl),
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        Self {
            prep: pipeline("sp_prep"),
            grow: pipeline("sp_grow"),
            ring: pipeline("sp_ring"),
            finish: pipeline("sp_finish"),
            line: pipeline("sp_line"),
        }
    }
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
        base.radius = op.radius as i32;
        base.picked = op.picked.map(|on| f32::from(u8::from(on)));
        base.mix_amt = op.mix;
        for (i, [x, y]) in op.along.iter().take(LINE_MAX).enumerate() {
            base.along[i / 2][(i % 2) * 2] = *x;
            base.along[i / 2][(i % 2) * 2 + 1] = *y;
        }
        let run =
            |pipe: &wgpu::ComputePipeline, a: &wgpu::Texture, b: &wgpu::Texture, p: Params| {
                let out = work_texture(ctx, w, h, "fx-minimax");
                self.dispatch(ctx, pipe, a, b, &out, w, h, bytemuck::bytes_of(&p));
                out
            };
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
            let taps = op.along.len().min(LINE_MAX);
            for from in (1..=taps).step_by(TAPS_PER_PASS) {
                let pass = Params {
                    from_dy: from as i32,
                    to_dy: taps.min(from + TAPS_PER_PASS - 1) as i32,
                    ..base
                };
                let next = run(&fx.line, &found, &found, pass);
                if taps > TAPS_PER_PASS {
                    ctx.flush();
                }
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
        let at = steps(radius);
        let mut rows: Option<wgpu::Texture> = None;
        let mut found: Option<wgpu::Texture> = None;
        for (i, &held) in at.iter().enumerate() {
            let next = at.get(i + 1).copied();
            let below = next.unwrap_or(radius + 1);
            let mut dys =
                (0..=radius).filter(|&dy| (held..below).contains(&half_width(radius, dy)));
            if let Some(first) = dys.next() {
                let last = dys.next_back().unwrap_or(first);
                for from in (first..=last).step_by(ROWS_PER_PASS as usize) {
                    let out = run(
                        &fx.ring,
                        rows.as_ref().unwrap_or(src),
                        found.as_ref().unwrap_or(src),
                        Params {
                            held: held as i32,
                            from_dy: from as i32,
                            to_dy: last.min(from + ROWS_PER_PASS - 1) as i32,
                            ..base
                        },
                    );
                    if radius > ROWS_PER_PASS {
                        ctx.flush();
                    }
                    if let Some(old) = found.replace(out) {
                        ctx.recycle(old);
                    }
                }
            }
            if let Some(next) = next {
                let out = run(
                    &fx.grow,
                    rows.as_ref().unwrap_or(src),
                    src,
                    Params {
                        offset: [(next - held) as i32, 0],
                        ..base
                    },
                );
                if let Some(old) = rows.replace(out) {
                    ctx.recycle(old);
                }
            }
        }
        if let Some(rows) = rows {
            ctx.recycle(rows);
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

fn half_width(radius: u32, dy: u32) -> u32 {
    (radius * radius + radius).saturating_sub(dy * dy).isqrt()
}
