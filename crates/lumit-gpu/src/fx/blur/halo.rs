use std::sync::OnceLock;

use super::GlowOctaveOp;
use crate::fx::lens_blur::{bind_layout, Slot};
use crate::fx::{work_texture, work_texture_as, FxEngine};
use crate::GpuContext;

const REACH: usize = 16;
const TERMS: usize = 5;
const TILE: u32 = 64;
const BAND: u32 = 224;

type Taps = [[f32; 8]; REACH + 1];

#[derive(Clone, Copy)]
pub(in crate::fx) struct HaloGrid {
    pub step: f32,
    pub size: [u32; 2],
    pub weight: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct Grid {
    step: f32,
    weight: f32,
    x: i32,
    y: i32,
    size: [i32; 2],
    spare: [i32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    count: i32,
    first: u32,
    from_row: i32,
    rows: i32,
    grids: [Grid; 5],
    taps: [Taps; 5],
    scale: [[f32; 8]; 5],
}

pub(in crate::fx) struct HaloFx {
    part_format: wgpu::TextureFormat,
    part: wgpu::BindGroupLayout,
    whole: wgpu::BindGroupLayout,
    shrink_across: wgpu::ComputePipeline,
    shrink_down: wgpu::ComputePipeline,
    convolve_across: wgpu::ComputePipeline,
    convolve_down: wgpu::ComputePipeline,
    grow_across: wgpu::ComputePipeline,
    grow_down: wgpu::ComputePipeline,
}

pub(in crate::fx) type LazyHalo = OnceLock<HaloFx>;

impl HaloFx {
    fn new(ctx: &GpuContext) -> Self {
        let deep = ctx.working() == wgpu::TextureFormat::Rgba32Float;
        let text = include_str!("../../fx_glow_exp.wgsl");
        let (part_format, text) = if deep {
            let text = text
                .replace("65504.0", "1e30")
                .replace("<rgba16float", "<rgba32float");
            (wgpu::TextureFormat::Rgba32Float, text)
        } else {
            (wgpu::TextureFormat::Rgba16Float, text.to_owned())
        };
        let module = ctx.effect_shader("fx-halo", &text);
        let compute = wgpu::ShaderStages::COMPUTE;
        let (tex, uniform) = (Slot::Tex, Slot::Uniform);
        let part = bind_layout(
            &ctx.device,
            "fx-halo-part",
            &[(0, tex), (3, uniform), (5, Slot::Store(part_format))],
            compute,
        );
        let whole = bind_layout(
            &ctx.device,
            "fx-halo",
            &[
                (0, tex),
                (1, tex),
                (2, Slot::Store(ctx.working())),
                (3, uniform),
            ],
            compute,
        );
        let part_layout = ctx.effect_layout("fx-halo-part", &[&part]);
        let whole_layout = ctx.effect_layout("fx-halo", &[&whole]);
        let pipe = |entry: &str| ctx.compute_pipeline(entry, Some(&part_layout), &module, entry);
        Self {
            part_format,
            shrink_across: pipe("shrink_across"),
            shrink_down: pipe("shrink_down"),
            convolve_across: pipe("convolve_across"),
            convolve_down: pipe("convolve_down"),
            grow_across: pipe("grow_across"),
            grow_down: ctx.compute_pipeline("grow_down", Some(&whole_layout), &module, "grow_down"),
            part,
            whole,
        }
    }
}

fn separable(lambda: f32, reach: f32) -> (Taps, [f32; 8]) {
    let fold = |i: usize| {
        if i == 0 {
            1.0
        } else {
            std::f64::consts::SQRT_2
        }
    };
    let mut left = [[0.0f64; REACH + 1]; REACH + 1];
    let mut total = 0.0;
    for (i, row) in left.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            let r = ((i * i + j * j) as f64).sqrt();
            let q = r / f64::from(reach);
            if q < 1.0 {
                let s = (q * 3.0 - 2.0).clamp(0.0, 1.0);
                let wt = (-r / f64::from(lambda)).exp() * (1.0 - s * s * (3.0 - 2.0 * s));
                *v = wt * fold(i) * fold(j);
                total += *v * fold(i) * fold(j);
            }
        }
    }
    let mut taps = [[0.0f32; 8]; REACH + 1];
    let mut scale = [0.0f32; 8];
    for term in 0..TERMS {
        let mut v: [f64; REACH + 1] = std::array::from_fn(|i| 1.0 / (1 + i + term) as f64);
        let mut size = 0.0;
        for _ in 0..24 {
            let next = left.map(|row| row.iter().zip(&v).map(|(a, b)| a * b).sum::<f64>());
            let length = next.iter().map(|x| x * x).sum::<f64>().sqrt();
            if length < total * 1e-12 {
                size = 0.0;
                break;
            }
            size = next.iter().zip(&v).map(|(a, b)| a * b).sum::<f64>()
                / v.iter().map(|x| x * x).sum::<f64>();
            v = next.map(|x| x / length);
        }
        if size == 0.0 {
            break;
        }
        for (row, a) in left.iter_mut().zip(v) {
            for (cell, b) in row.iter_mut().zip(v) {
                *cell -= size * a * b;
            }
        }
        let spread: f64 = v.iter().enumerate().map(|(i, x)| x.abs() * fold(i)).sum();
        for (i, tap) in taps.iter_mut().enumerate() {
            tap[term] = (v[i] / fold(i) / spread) as f32;
        }
        scale[term] = (size * spread * spread / total) as f32;
    }
    (taps, scale)
}

impl Params {
    fn new(grids: &[HaloGrid], first: bool) -> Self {
        let mut p: Self = bytemuck::Zeroable::zeroed();
        p.count = grids.len() as i32;
        p.first = u32::from(first);
        let (mut x, mut y) = (0, 0);
        for (slot, g) in p.grids.iter_mut().zip(grids) {
            *slot = Grid {
                step: g.step,
                weight: g.weight,
                x: x as i32,
                y: y as i32,
                size: g.size.map(|n| n as i32),
                spare: [0; 2],
            };
            x += g.size[0].next_multiple_of(TILE);
            y += g.size[1];
        }
        p
    }
}

fn shared_size(grids: &[HaloGrid]) -> [u32; 2] {
    let before: u32 = grids
        .iter()
        .rev()
        .skip(1)
        .map(|g| g.size[0].next_multiple_of(TILE))
        .sum();
    [
        before + grids.last().map_or(1, |g| g.size[0]),
        grids.iter().map(|g| g.size[1]).max().unwrap_or(1),
    ]
}

impl FxEngine {
    fn halo_pass(
        &self,
        ctx: &GpuContext,
        pipe: &wgpu::ComputePipeline,
        [src, dst]: [&wgpu::Texture; 2],
        halo: Option<&wgpu::Texture>,
        p: &Params,
        groups: [u32; 2],
    ) {
        use wgpu::util::DeviceExt;
        let fx = self.halo.get_or_init(|| HaloFx::new(ctx));
        let params = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-halo-params"),
                contents: bytemuck::bytes_of(p),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let views = [src, halo.unwrap_or(src), dst].map(|t| t.create_view(&Default::default()));
        let tex = |binding: u32, i: usize| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(&views[i]),
        };
        let uniform = wgpu::BindGroupEntry {
            binding: 3,
            resource: params.as_entire_binding(),
        };
        let group = |layout: &wgpu::BindGroupLayout, entries: &[wgpu::BindGroupEntry<'_>]| {
            ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fx-halo"),
                layout,
                entries,
            })
        };
        let bind = if halo.is_some() {
            group(&fx.whole, &[tex(0, 0), tex(1, 1), tex(2, 2), uniform])
        } else {
            group(&fx.part, &[tex(0, 0), uniform, tex(5, 2)])
        };
        let mut enc = ctx.encoder("fx-halo");
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("fx-halo"),
            timestamp_writes: None,
        });
        pass.set_pipeline(pipe);
        pass.set_bind_group(0, &bind, &[]);
        pass.dispatch_workgroups(groups[0], groups[1], 1);
    }

    pub(in crate::fx) fn shrink(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        grids: &[HaloGrid],
    ) -> wgpu::Texture {
        let fx = self.halo.get_or_init(|| HaloFx::new(ctx));
        let part = |w: u32, h: u32| work_texture_as(ctx, w, h, fx.part_format, "fx-halo-part");
        let p = Params::new(grids, true);
        let ([w, h], tall) = (shared_size(grids), src.height());
        let across = part(w, tall);
        let groups = [w.div_ceil(8), tall.div_ceil(8)];
        self.halo_pass(ctx, &fx.shrink_across, [src, &across], None, &p, groups);
        let coarse = part(w, h);
        let groups = [w.div_ceil(8), h.div_ceil(8)];
        self.halo_pass(ctx, &fx.shrink_down, [&across, &coarse], None, &p, groups);
        ctx.recycle(across);
        coarse
    }

    pub(in crate::fx) fn grow(
        &self,
        ctx: &GpuContext,
        coarse: &wgpu::Texture,
        grids: &[HaloGrid],
        w: u32,
        h: u32,
        onto: Option<wgpu::Texture>,
    ) -> wgpu::Texture {
        let fx = self.halo.get_or_init(|| HaloFx::new(ctx));
        let p = Params::new(grids, onto.is_none());
        let tall = grids.iter().map(|g| g.size[1]).sum::<u32>();
        let across = work_texture_as(ctx, w, tall, fx.part_format, "fx-halo-part");
        let groups = [w.div_ceil(8), tall.div_ceil(8)];
        self.halo_pass(ctx, &fx.grow_across, [coarse, &across], None, &p, groups);
        let out = work_texture(ctx, w, h, "fx-halo");
        let groups = [w.div_ceil(8), h.div_ceil(8)];
        let halo = onto.as_ref().unwrap_or(&across);
        self.halo_pass(ctx, &fx.grow_down, [&across, &out], Some(halo), &p, groups);
        ctx.recycle(across);
        if let Some(spent) = onto {
            ctx.recycle(spent);
        }
        out
    }

    pub(in crate::fx) fn glow_exponential(
        &self,
        ctx: &GpuContext,
        bright: &wgpu::Texture,
        w: u32,
        h: u32,
        octaves: &[GlowOctaveOp],
    ) -> wgpu::Texture {
        let fx = self.halo.get_or_init(|| HaloFx::new(ctx));
        let widest = ctx
            .device
            .limits()
            .max_texture_dimension_2d
            .min(w + 5 * TILE);
        let mut halo = None;
        let mut rest = octaves;
        while !rest.is_empty() {
            let mut width = 0;
            let fits = rest.iter().take_while(|o| {
                width += o.grid[0].next_multiple_of(TILE);
                width <= widest
            });
            let (now, later) = rest.split_at(fits.count().max(1));
            rest = later;
            let grids: Vec<_> = now
                .iter()
                .map(|o| HaloGrid {
                    step: o.step,
                    size: o.grid,
                    weight: o.weight,
                })
                .collect();
            let coarse = self.shrink(ctx, bright, &grids);
            let mut p = Params::new(&grids, true);
            for (i, o) in now.iter().enumerate() {
                (p.taps[i], p.scale[i]) = separable(o.lambda, o.reach);
            }
            let [cw, ch] = shared_size(&grids);
            let lit = work_texture_as(ctx, cw, ch, fx.part_format, "fx-halo-part");
            let rows = BAND.min(ch);
            let read = rows + 2 * REACH as u32;
            let terms = work_texture_as(
                ctx,
                cw,
                read * TERMS as u32,
                fx.part_format,
                "fx-halo-terms",
            );
            p.rows = rows as i32;
            for from in (0..ch).step_by(rows as usize) {
                p.from_row = from as i32;
                let groups = [cw.div_ceil(TILE), read];
                self.halo_pass(
                    ctx,
                    &fx.convolve_across,
                    [&coarse, &terms],
                    None,
                    &p,
                    groups,
                );
                let groups = [cw, rows.div_ceil(TILE)];
                self.halo_pass(ctx, &fx.convolve_down, [&terms, &lit], None, &p, groups);
            }
            ctx.recycle(coarse);
            ctx.recycle(terms);
            halo = Some(self.grow(ctx, &lit, &grids, w, h, halo));
            ctx.recycle(lit);
        }
        halo.unwrap_or_else(|| work_texture(ctx, w, h, "fx-halo"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_terms_add_up_to_the_round_exponential() {
        for lambda in [0.1f32, 0.285, 0.57, 0.95, 1.0] {
            let (taps, scale) = separable(lambda, 16.0 * lambda);
            let at = |i: i32, j: i32| -> f64 {
                (0..TERMS)
                    .map(|k| {
                        let tap = |n: i32| f64::from(taps[n.unsigned_abs() as usize][k]);
                        tap(i) * tap(j) * f64::from(scale[k])
                    })
                    .sum()
            };
            let round = |i: i32, j: i32| -> f64 {
                let r = f64::from(i * i + j * j).sqrt();
                let q = r / (16.0 * f64::from(lambda));
                let s = (q * 3.0 - 2.0).clamp(0.0, 1.0);
                if q < 1.0 {
                    (-r / f64::from(lambda)).exp() * (1.0 - s * s * (3.0 - 2.0 * s))
                } else {
                    0.0
                }
            };
            let every = || (-16..=16).flat_map(|i| (-16..=16).map(move |j| (i, j)));
            let total: f64 = every().map(|(i, j)| round(i, j)).sum();
            let off: f64 = every()
                .map(|(i, j)| (at(i, j) - round(i, j) / total).abs())
                .sum();
            assert!(off < 6e-5, "decay {lambda}: off by {off}");
        }
    }
}
