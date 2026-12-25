use super::{cross3, dot3, sub3, LightingFx, LightingKind, LightingLight};
use super::{DIFFUSION_SPREAD, SQUARE_FORMAT};
use crate::fx::FxEngine;
use crate::GpuContext;
use wgpu::util::DeviceExt;

pub const FEW_CASTERS: usize = 16;

const BIN_SIDE: usize = 32;
const FACE_WORDS: usize = 5;
const WIDEST_PAGE: u32 = 2048;
const MOST_BINNED: usize = 4 << 20;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CasterPlane {
    pub origin: [f32; 3],
    pub u: [f32; 3],
    pub v: [f32; 3],
    pub transmission: f32,
    pub opacity: f32,
}

pub struct ShadowCasters {
    pub(crate) texture: wgpu::Texture,
    planes: Vec<CasterPlane>,
    page: u32,
    list: wgpu::Buffer,
    bins: wgpu::Buffer,
    lights: Vec<LightingLight>,
}

pub(crate) fn variant(many: bool) -> std::collections::HashMap<String, f64> {
    [("MANY".to_owned(), f64::from(u8::from(many)))].into()
}

impl ShadowCasters {
    pub(crate) fn many(casters: Option<&Self>) -> bool {
        casters.is_some_and(|c| c.planes.len() > FEW_CASTERS)
    }

    pub(crate) fn head(casters: Option<&Self>) -> [f32; 2] {
        casters.map_or([0.0; 2], |c| [c.planes.len() as f32, c.page as f32])
    }

    pub(crate) fn all(casters: Option<&Self>, l: &LightingLight) -> u32 {
        casters.map_or(0, |c| c.reads(l, |_, _| true))
    }

    pub(crate) fn reads(
        &self,
        l: &LightingLight,
        shades: impl Fn(usize, &CasterPlane) -> bool,
    ) -> u32 {
        if self.planes.len() > FEW_CASTERS {
            return (self.lights.iter())
                .position(|k| k == l)
                .map_or(0, |i| i as u32 + 1);
        }
        self.planes
            .iter()
            .enumerate()
            .filter(|&(i, p)| shades(i, p))
            .fold(0, |m, (i, _)| m | (1 << i))
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuCaster {
    origin: [f32; 4],
    u: [f32; 4],
    v: [f32; 4],
    place: [f32; 4],
    cell: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SquareParams {
    places: [[u32; 4]; 4],
    opacities: [f32; 4],
    corner: [u32; 2],
    side: u32,
    flags: u32,
}

pub(crate) fn none(device: &wgpu::Device) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("fx-shadow-no-casters"),
        contents: bytemuck::bytes_of(&GpuCaster::default()),
        usage: wgpu::BufferUsages::STORAGE,
    })
}

pub(crate) fn layout(first: u32, stages: wgpu::ShaderStages) -> [wgpu::BindGroupLayoutEntry; 2] {
    [first, first + 1].map(|binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: stages,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    })
}

pub(crate) fn entries<'a>(
    first: u32,
    casters: Option<&'a ShadowCasters>,
    none: &'a wgpu::Buffer,
) -> [wgpu::BindGroupEntry<'a>; 2] {
    let (list, bins) = casters.map_or((none, none), |c| (&c.list, &c.bins));
    [(first, list), (first + 1, bins)].map(|(binding, b)| wgpu::BindGroupEntry {
        binding,
        resource: b.as_entire_binding(),
    })
}

fn len(v: [f32; 3]) -> f32 {
    dot3(v, v).sqrt()
}

fn at(p: &CasterPlane, a: f32, b: f32) -> [f32; 3] {
    [0, 1, 2].map(|k| p.origin[k] + p.u[k] * a + p.v[k] * b)
}

fn centre(l: &LightingLight) -> [f32; 3] {
    [0, 1, 2].map(|k| l.corners.iter().map(|c| c[k]).sum::<f32>() * 0.25)
}

fn casts(l: &LightingLight) -> bool {
    l.kind != LightingKind::Ambient && l.shadow_darkness > 0.0
}

fn last_level(side: u32) -> u32 {
    side.max(1).ilog2()
}

fn fill(long: f32, spread: f32) -> f32 {
    (1.0 / (1.0 + 2.5 * spread.max(0.0) / long)).min(0.75)
}

fn caster_box(size: u32, u_len: f32, v_len: f32, spread: f32) -> [u32; 4] {
    let long = u_len.max(v_len).max(1e-6);
    let full = size as f32 * fill(long, spread);
    let w = ((full * u_len / long).round() as u32).clamp(1, size);
    let h = ((full * v_len / long).round() as u32).clamp(1, size);
    [(size - w) / 2, (size - h) / 2, w, h]
}

pub struct Landing<'a> {
    pub lights: &'a [LightingLight],
    pub points: &'a [[f32; 3]],
    pub pitch: f32,
    pub spread: f32,
}

#[must_use]
pub fn caster_sides(
    casters: &[(&wgpu::Texture, CasterPlane)],
    lands: &Landing<'_>,
    most: u32,
    room: u64,
) -> Vec<u32> {
    let lights: Vec<([f32; 3], f32)> = lands
        .lights
        .iter()
        .filter(|l| casts(l) && l.kind != LightingKind::Parallel)
        .map(|l| {
            let c = centre(l);
            let far = lands.points.iter().map(|p| len(sub3(*p, c)));
            (c, far.fold(0.0, f32::max))
        })
        .collect();
    let wanted = |(t, p): &(&wgpu::Texture, CasterPlane)| {
        let long = len(p.u).max(len(p.v)).max(1e-6);
        let half = len(sub3(at(p, 1.0, 1.0), p.origin)) * 0.5;
        let thrown = lights
            .iter()
            .map(|(c, far)| far / (len(sub3(at(p, 0.5, 0.5), *c)) - half).max(long * 0.05))
            .fold(1.0, f32::max);
        let texels = (t.width().max(t.height()) as f32).max(long * thrown / lands.pitch.max(1e-3));
        ((texels / fill(long, lands.spread)).min(most as f32).ceil() as u32)
            .next_power_of_two()
            .clamp(64.min(most), most)
    };
    let mut sides: Vec<u32> = casters.iter().map(wanted).collect();
    let mut most = most;
    while most > 64 && page_bytes(casters, &sides) > room {
        most /= 2;
        for s in &mut sides {
            *s = (*s).min(most);
        }
    }
    sides
}

fn page_bytes(casters: &[(&wgpu::Texture, CasterPlane)], sides: &[u32]) -> u64 {
    let cells = laid(casters, sides);
    let texels: u64 = cells.iter().map(|c| u64::from(c.side).pow(2)).sum();
    texels * 4 * 4 / 3
}

struct Cell {
    side: u32,
    page: u32,
    corner: [u32; 2],
    held: Vec<usize>,
    packed: bool,
}

fn laid(casters: &[(&wgpu::Texture, CasterPlane)], sides: &[u32]) -> Vec<Cell> {
    let cell = |side, i, packed| Cell {
        side,
        page: 0,
        corner: [0; 2],
        held: vec![i],
        packed,
    };
    if casters.len() <= FEW_CASTERS {
        let side = sides.iter().copied().max().unwrap_or(0);
        return (0..casters.len())
            .map(|i| Cell {
                page: i as u32,
                ..cell(side, i, false)
            })
            .collect();
    }
    let mut order: Vec<usize> = (0..casters.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(sides[i]));
    let mut cells: Vec<Cell> = Vec::new();
    let mut open: Option<usize> = None;
    for i in order {
        let packed = casters[i].1.transmission <= 0.0;
        let room = open
            .filter(|_| packed)
            .and_then(|k| cells.get_mut(k))
            .filter(|c| c.side == sides[i] && c.held.len() < 4);
        if let Some(c) = room {
            c.held.push(i);
            continue;
        }
        if packed {
            open = Some(cells.len());
        }
        cells.push(cell(sides[i], i, packed));
    }
    cells
}

fn paged(cells: &mut [Cell], few: bool) -> (u32, u32) {
    let widest = cells.iter().map(|c| c.side).max().unwrap_or(1);
    if few {
        return (widest, cells.len() as u32);
    }
    let area: u64 = cells.iter().map(|c| u64::from(c.side).pow(2)).sum();
    let page = ((area as f64).sqrt().ceil() as u32)
        .next_power_of_two()
        .clamp(widest, WIDEST_PAGE.max(widest));
    let whole = u64::from(page).pow(2);
    let mut next = 0u64;
    for c in cells.iter_mut() {
        let own = u64::from(c.side).pow(2);
        let mut code = next % whole / own;
        (c.page, c.corner) = ((next / whole) as u32, [0; 2]);
        let mut step = c.side;
        while code > 0 {
            c.corner[0] += step * (code & 1) as u32;
            c.corner[1] += step * (code >> 1 & 1) as u32;
            (code, step) = (code >> 2, step * 2);
        }
        next += own;
    }
    (page, next.div_ceil(whole) as u32)
}

type Rect = [[f32; 2]; 2];

fn seen_from(quad: &[[f32; 3]; 4], from: [f32; 3], face: usize) -> Option<Rect> {
    let (k, sign) = (face / 2, if face % 2 == 0 { 1.0 } else { -1.0 });
    let (i, j) = [(1, 2), (0, 2), (0, 1)][k];
    let mut poly: Vec<[f32; 3]> = quad
        .iter()
        .map(|p| {
            let d = sub3(*p, from);
            [d[i], d[j], d[k] * sign]
        })
        .collect();
    for side in [[1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0f32]] {
        let inside = |p: &[f32; 3]| p[2] * 1.001 + side[0] * p[0] + side[1] * p[1];
        let mut kept = Vec::with_capacity(poly.len() + 1);
        for (n, a) in poly.iter().enumerate() {
            let b = &poly[(n + 1) % poly.len()];
            let (da, db) = (inside(a), inside(b));
            if da >= 0.0 {
                kept.push(*a);
            }
            if (da >= 0.0) != (db >= 0.0) {
                let t = da / (da - db);
                kept.push([0, 1, 2].map(|c| a[c] + (b[c] - a[c]) * t));
            }
        }
        poly = kept;
    }
    if poly.is_empty() {
        return None;
    }
    let scale = poly.iter().map(|p| p[2]).fold(0.0, f32::max);
    if poly.iter().any(|p| p[2] <= scale * 1e-4) {
        return Some([[-1.01; 2], [1.01; 2]]);
    }
    Some(rect(
        poly.iter()
            .map(|p| [p[0] / p[2] * sign, p[1] / p[2] * sign]),
    ))
}

fn thrown_along(quad: &[[f32; 3]; 4], axis: [f32; 3], face: usize) -> Option<Rect> {
    let k = main_axis(axis);
    if face != k * 2 + usize::from(axis[k] < 0.0) {
        return None;
    }
    let (i, j) = [(1, 2), (0, 2), (0, 1)][k];
    let on = |p: &[f32; 3]| [i, j].map(|c| p[c] - axis[c] / axis[k] * p[k]);
    Some(rect(quad.iter().map(on)))
}

fn main_axis(d: [f32; 3]) -> usize {
    let a = d.map(f32::abs);
    if a[0] >= a[1] && a[0] >= a[2] {
        0
    } else if a[1] >= a[2] {
        1
    } else {
        2
    }
}

fn rect(points: impl Iterator<Item = [f32; 2]>) -> Rect {
    points.fold([[f32::MAX; 2], [f32::MIN; 2]], |[lo, hi], p| {
        [
            [lo[0].min(p[0]), lo[1].min(p[1])],
            [hi[0].max(p[0]), hi[1].max(p[1])],
        ]
    })
}

fn reach(p: &CasterPlane, place: [f32; 4], side: u32, spread: f32) -> Option<[[f32; 3]; 4]> {
    let (u, v) = (len(p.u), len(p.v));
    if u < 1e-6 || v < 1e-6 || len(cross3(p.u, p.v)) < 1e-9 {
        return None;
    }
    let texels = spread * place[2] * side as f32 / u;
    let soft = (texels * 7.0 + 2.0) / side as f32;
    let [a, b] = [0, 1].map(|k| {
        let margin = place[k].max(1.0 - place[k] - place[k + 2]);
        soft.min(margin + (texels * 2.0 + 1.0) / side as f32) / place[k + 2]
    });
    Some([
        at(p, -a, -b),
        at(p, 1.0 + a, -b),
        at(p, 1.0 + a, 1.0 + b),
        at(p, -a, 1.0 + b),
    ])
}

/// The lights left out of the bins, once those are full, try every caster.
fn binned(casters: &[(CasterPlane, [f32; 4], u32)], lights: &mut Vec<LightingLight>) -> Vec<u32> {
    let n = casters.len();
    let mut out: Vec<u32> = (0..n as u32).collect();
    out.resize(n + lights.len() * 6 * FACE_WORDS, 0);
    let mut fits = 0;
    for (slot, l) in lights.iter().enumerate() {
        let before = out.len();
        let spread = l.shadow_diffusion * DIFFUSION_SPREAD;
        let quads: Vec<_> = (casters.iter())
            .map(|(p, place, side)| reach(p, *place, *side, spread))
            .collect();
        for face in 0..6 {
            let from = centre(l);
            let rects: Vec<(u32, Rect)> = quads
                .iter()
                .enumerate()
                .filter_map(|(i, q)| {
                    let r = match l.kind {
                        LightingKind::Parallel => thrown_along(q.as_ref()?, l.axis, face),
                        _ => seen_from(q.as_ref()?, from, face),
                    };
                    Some((i as u32, r?))
                })
                .collect();
            let Some((lo, per)) = grid(&rects) else {
                continue;
            };
            let head = n + (slot * 6 + face) * FACE_WORDS;
            let first = out.len();
            out[head..head + FACE_WORDS].copy_from_slice(&[
                lo[0].to_bits(),
                lo[1].to_bits(),
                per[0].to_bits(),
                per[1].to_bits(),
                first as u32,
            ]);
            fill_bins(&mut out, &rects, lo, per);
        }
        if out.len() > MOST_BINNED {
            out.truncate(before);
            break;
        }
        fits = slot + 1;
    }
    lights.truncate(fits);
    out
}

fn grid(rects: &[(u32, Rect)]) -> Option<([f32; 2], [f32; 2])> {
    if rects.is_empty() {
        return None;
    }
    let [lo, hi] = rect(rects.iter().flat_map(|(_, r)| *r));
    let slack = [0, 1].map(|k| (hi[k] - lo[k]) * 0.01 + lo[k].abs().max(hi[k].abs()) * 1e-4 + 1e-4);
    let per = [0, 1].map(|k| BIN_SIDE as f32 / (hi[k] - lo[k] + slack[k] * 2.0));
    Some(([0, 1].map(|k| lo[k] - slack[k]), per))
}

fn fill_bins(out: &mut Vec<u32>, rects: &[(u32, Rect)], lo: [f32; 2], per: [f32; 2]) {
    let edge = |v: f32, k: usize, by: f32| {
        (((v - lo[k]) * per[k] + by).floor().max(0.0) as usize).min(BIN_SIDE - 1)
    };
    let over = |r: &Rect| {
        let cols = edge(r[0][0], 0, -0.1)..=edge(r[1][0], 0, 0.1);
        (edge(r[0][1], 1, -0.1)..=edge(r[1][1], 1, 0.1))
            .flat_map(move |y| cols.clone().map(move |x| y * BIN_SIDE + x))
    };
    let first = out.len();
    out.resize(first + BIN_SIDE * BIN_SIDE + 1, 0);
    let mut counts = vec![0u32; BIN_SIDE * BIN_SIDE];
    for (_, r) in rects {
        over(r).for_each(|b| counts[b] += 1);
    }
    let mut next = out.len() as u32;
    for (b, c) in counts.iter_mut().enumerate() {
        out[first + b] = next;
        next += *c;
        *c = out[first + b];
    }
    out[first + BIN_SIDE * BIN_SIDE] = next;
    out.resize(next as usize, 0);
    for (i, r) in rects {
        for b in over(r) {
            out[counts[b] as usize] = *i;
            counts[b] += 1;
        }
    }
}

impl LightingFx {
    fn square_group(
        &self,
        device: &wgpu::Device,
        params: &wgpu::Buffer,
        from: [&wgpu::TextureView; 4],
        to: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        let view = |binding, v| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(v),
        };
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-shadow-square"),
            layout: &self.square_layout,
            entries: &[
                view(0, from[0]),
                view(2, to),
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: params.as_entire_binding(),
                },
                view(4, from[1]),
                view(5, from[2]),
                view(6, from[3]),
            ],
        })
    }
}

impl FxEngine {
    pub fn shadow_casters(
        &self,
        ctx: &GpuContext,
        casters: &[(&wgpu::Texture, CasterPlane)],
        sides: &[u32],
        encoded: bool,
        (spread, lights): (f32, &[LightingLight]),
    ) -> Option<ShadowCasters> {
        let least = sides.iter().copied().min().unwrap_or(0);
        if casters.is_empty() || casters.len() != sides.len() || least < 8 {
            return None;
        }
        let (fx, device) = (&self.lighting, &ctx.device);
        let few = casters.len() <= FEW_CASTERS;
        let mut cells = laid(casters, sides);
        let (page, pages) = paged(&mut cells, few);
        let last = last_level(cells.iter().map(|c| c.side).max().unwrap_or(page));
        let bytes: u64 = (0..=last)
            .map(|k| crate::texture_bytes(SQUARE_FORMAT, page >> k, page >> k))
            .sum();
        ctx.charge_vram(bytes * u64::from(pages));
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("fx-shadow-casters"),
            size: wgpu::Extent3d {
                width: page,
                height: page,
                depth_or_array_layers: pages,
            },
            mip_level_count: last + 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: SQUARE_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
            view_formats: &[],
        });
        let view = |layer: u32, level: u32| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                label: Some("fx-shadow-square"),
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_mip_level: level,
                mip_level_count: Some(1),
                base_array_layer: layer,
                array_layer_count: Some(1),
                ..Default::default()
            })
        };
        let blank = fx.empty.create_view(&Default::default());
        let mut list = vec![GpuCaster::default(); casters.len()];
        let mut placed: Vec<_> = casters.iter().map(|c| (c.1, [0.0; 4], 0)).collect();
        let mut enc = ctx.encoder("fx-shadow-casters");
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("fx-shadow-square"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&fx.square);
        let mut params = None;
        for c in &cells {
            let mut p = SquareParams {
                places: [[0; 4]; 4],
                opacities: [0.0; 4],
                corner: c.corner,
                side: c.side,
                flags: u32::from(encoded) | u32::from(c.packed) << 1,
            };
            let mut from = [const { None }; 4];
            for (k, &i) in c.held.iter().enumerate() {
                let (src, plane) = casters[i];
                let place = caster_box(c.side, len(plane.u), len(plane.v), spread);
                (p.places[k], p.opacities[k]) = (place, plane.opacity.clamp(0.0, 1.0));
                from[k] = Some(src.create_view(&Default::default()));
                let share = |t: u32| t as f32 / page as f32;
                let place = place.map(|t| t as f32 / c.side as f32);
                let channel = if c.packed { k as f32 + 1.0 } else { 0.0 };
                list[i] = GpuCaster {
                    origin: super::v4(plane.origin, plane.transmission),
                    u: super::v4(plane.u, channel),
                    v: super::v4(plane.v, last_level(c.side) as f32),
                    place,
                    cell: [
                        c.page as f32,
                        share(c.corner[0]),
                        share(c.corner[1]),
                        share(c.side),
                    ],
                };
                placed[i] = (plane, place, c.side);
            }
            let ubuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-shadow-square-params"),
                contents: bytemuck::bytes_of(&p),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let from = from.each_ref().map(|v| v.as_ref().unwrap_or(&blank));
            let group = fx.square_group(device, &ubuf, from, &view(c.page, 0));
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(c.side.div_ceil(8), c.side.div_ceil(8), 1);
            params = Some(ubuf);
        }
        pass.set_pipeline(&fx.halve);
        for (level, layer) in (1..=last).flat_map(|k| (0..pages).map(move |p| (k, p))) {
            let from = view(layer, level - 1);
            let from = [&from, &blank, &blank, &blank];
            let group = fx.square_group(device, params.as_ref()?, from, &view(layer, level));
            let n = (page >> level).max(1).div_ceil(8);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(n, n, 1);
        }
        drop(pass);
        drop(enc);
        let mut kept: Vec<LightingLight> = Vec::new();
        for l in lights.iter().filter(|l| !few && casts(l)) {
            if !kept.contains(l) {
                kept.push(*l);
            }
        }
        let bins = if few {
            vec![0]
        } else {
            binned(&placed, &mut kept)
        };
        let storage = |label, contents: &[u8]| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage: wgpu::BufferUsages::STORAGE,
            })
        };
        Some(ShadowCasters {
            texture,
            planes: casters.iter().map(|(_, p)| *p).collect(),
            page,
            list: storage("fx-shadow-list", bytemuck::cast_slice(&list)),
            bins: storage("fx-shadow-bins", bytemuck::cast_slice(&bins)),
            lights: kept,
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
