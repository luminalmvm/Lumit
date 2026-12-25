use std::sync::OnceLock;

use wgpu::util::DeviceExt;

use crate::GpuContext;

use super::blur::BlurOp;
use super::lens_blur::{bind_layout, Slot};
use super::{work_texture, FxEngine};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct TilesOp {
    pub side: u32,
    pub across: u32,
    pub down: u32,
    pub spans: Vec<[i32; 2]>,
    pub entries: Vec<i32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ShiftOp {
    pub blocks: Vec<[i32; 8]>,
    pub blend: u32,
    pub tiles: TilesOp,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SortOp {
    pub path: u32,
    pub cos: f32,
    pub sin: f32,
    pub centre: [f32; 2],
    pub middle: [f32; 2],
    pub line_w: u32,
    pub line_h: u32,
    pub cell: u32,
    pub lines: u32,
    pub trigger: u32,
    pub key: u32,
    pub tie: u32,
    pub edge: Option<f32>,
    pub lower: f32,
    pub upper: f32,
    pub shortest: u32,
    pub longest: u32,
    pub falling: bool,
    pub show: u32,
    pub turn: u32,
    pub progress: f32,
    pub starts: Vec<u32>,
    pub stretches: Vec<[u32; 4]>,
    pub cells: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JpegOp {
    pub size: u32,
    pub key: u32,
    pub step: i32,
    pub damaged: f32,
    pub detail: f32,
    pub levels: u32,
    pub lead: [i32; 2],
    pub skip: [i32; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Keeps {
    pub shift: f32,
    pub sort: f32,
    pub blur: f32,
    pub jpeg: f32,
    pub warp: f32,
    pub split: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GrainOp {
    pub seed: u32,
    pub scale: f32,
    pub layers: u32,
    pub roughness: f32,
    pub colour: [f32; 3],
    pub depth: f32,
    pub origin: [i32; 2],
}

#[derive(Debug, Clone, PartialEq)]
pub struct ShapeSetOp {
    pub shapes: Vec<[i32; 8]>,
    pub colour: [f32; 4],
    pub blend: u32,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ShapesOp {
    pub sets: Vec<ShapeSetOp>,
    pub tiles: TilesOp,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BlockBlurOp {
    pub size: f32,
    pub rects: Vec<[i32; 4]>,
    pub area: [u32; 4],
    pub tiles: TilesOp,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct TvSignalOp {
    pub shift: Option<ShiftOp>,
    pub sort: Option<SortOp>,
    pub shapes: Option<ShapesOp>,
    pub blur: Option<BlockBlurOp>,
    pub jpeg: Option<JpegOp>,
    pub grain: Option<GrainOp>,
    pub warp: Option<Vec<i32>>,
    pub split: Option<[[i32; 3]; 3]>,
    pub keep: Keeps,
}

#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    i: [[i32; 4]; 10],
    f: [[f32; 4]; 8],
}

pub(super) struct TvSignalFx {
    layout: wgpu::BindGroupLayout,
    blocks: wgpu::ComputePipeline,
    measure: wgpu::ComputePipeline,
    cells: wgpu::ComputePipeline,
    lines: wgpu::ComputePipeline,
    sorted: wgpu::ComputePipeline,
    shapes: wgpu::ComputePipeline,
    blur: wgpu::ComputePipeline,
    jpeg: wgpu::ComputePipeline,
    grain: wgpu::ComputePipeline,
    warp: wgpu::ComputePipeline,
    split: wgpu::ComputePipeline,
}

pub(super) type LazyTvSignal = OnceLock<TvSignalFx>;

impl TvSignalFx {
    pub(super) fn new(ctx: &GpuContext) -> Self {
        let module = ctx.effect_shader(
            "fx-tv-signal",
            concat!(
                include_str!("../fx_blend_core.wgsl"),
                include_str!("../fx_noise_core.wgsl"),
                include_str!("../fx_tv_signal.wgsl")
            ),
        );
        let layout = bind_layout(
            &ctx.device,
            "fx-tv-signal",
            &[
                (0, Slot::Tex),
                (1, Slot::Tex),
                (2, Slot::Store(ctx.working())),
                (3, Slot::Uniform),
                (5, Slot::Spans),
                (6, Slot::StorageRw),
            ],
            wgpu::ShaderStages::COMPUTE,
        );
        let pl = ctx.effect_layout("fx-tv-signal", &[&layout]);
        let pipeline = |entry: &str| ctx.compute_pipeline(entry, Some(&pl), &module, entry);
        Self {
            blocks: pipeline("tv_blocks"),
            measure: pipeline("tv_measure"),
            cells: pipeline("tv_cells"),
            lines: pipeline("tv_lines"),
            sorted: pipeline("tv_sorted"),
            shapes: pipeline("tv_shapes"),
            blur: pipeline("tv_blur"),
            jpeg: pipeline("tv_jpeg"),
            grain: pipeline("tv_grain"),
            warp: pipeline("tv_warp"),
            split: pipeline("tv_split"),
            layout,
        }
    }
}

fn list(ctx: &GpuContext, label: &str, bytes: &[u8]) -> wgpu::Buffer {
    let contents = if bytes.is_empty() {
        &[0; 16][..]
    } else {
        bytes
    };
    ctx.device
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(label),
            contents,
            usage: wgpu::BufferUsages::STORAGE,
        })
}

fn order_buffer(ctx: &GpuContext, cells: u32) -> wgpu::Buffer {
    ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("fx-tv-signal-order"),
        size: u64::from(cells.max(1)) * 8,
        usage: wgpu::BufferUsages::STORAGE,
        mapped_at_creation: false,
    })
}

fn fits(ctx: &GpuContext, cells: u32) -> bool {
    let limits = ctx.device.limits();
    let most = u64::from(limits.max_storage_buffer_binding_size).min(limits.max_buffer_size);
    u64::from(cells) * 8 <= most
}

fn tiled(items: &[i32], tiles: &TilesOp, params: &mut Params) -> Vec<i32> {
    let spans_at = items.len();
    let entries_at = spans_at + tiles.spans.len() * 2;
    params.i[1] = [
        tiles.across as i32,
        spans_at as i32,
        entries_at as i32,
        tiles.side as i32,
    ];
    let mut out = items.to_vec();
    out.extend_from_slice(bytemuck::cast_slice(&tiles.spans));
    out.extend_from_slice(&tiles.entries);
    out
}

struct Pass<'a> {
    pipe: &'a wgpu::ComputePipeline,
    aux: Option<&'a wgpu::Texture>,
    params: Params,
    rec: Option<&'a wgpu::Buffer>,
    order: Option<&'a wgpu::Buffer>,
    groups: [u32; 3],
}

struct Chain<'a> {
    ctx: &'a GpuContext,
    fx: &'a TvSignalFx,
    src: &'a wgpu::Texture,
    cur: Option<wgpu::Texture>,
    size: [u32; 2],
    no_list: wgpu::Buffer,
    no_order: wgpu::Buffer,
}

impl Chain<'_> {
    fn params(&self, a: i32, b: i32, keep: f32) -> Params {
        let mut params = Params::default();
        params.i[0] = [self.size[0] as i32, self.size[1] as i32, a, b];
        params.f[7][0] = keep;
        params
    }

    fn picture(&self) -> &wgpu::Texture {
        self.cur.as_ref().unwrap_or(self.src)
    }

    fn pixels(&self) -> [u32; 3] {
        [self.size[0].div_ceil(8), self.size[1].div_ceil(8), 1]
    }

    fn blank(&self) -> wgpu::Texture {
        work_texture(self.ctx, self.size[0], self.size[1], "fx-tv-signal")
    }

    fn stage(&mut self, pass: Pass<'_>) {
        let out = self.blank();
        self.pass(&out, pass);
        if let Some(old) = self.cur.replace(out) {
            self.ctx.recycle(old);
        }
    }

    fn pass(&self, dst: &wgpu::Texture, pass: Pass<'_>) {
        let ctx = self.ctx;
        let uniform = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-tv-signal-params"),
                contents: bytemuck::bytes_of(&pass.params),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let src = self.picture();
        let view = |t: &wgpu::Texture| t.create_view(&Default::default());
        let views = [view(src), view(pass.aux.unwrap_or(src)), view(dst)];
        let texture = |binding: u32| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(&views[binding as usize]),
        };
        let list = pass.rec.unwrap_or(&self.no_list);
        let order = pass.order.unwrap_or(&self.no_order);
        let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-tv-signal"),
            layout: &self.fx.layout,
            entries: &[
                texture(0),
                texture(1),
                texture(2),
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: list.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: order.as_entire_binding(),
                },
            ],
        });
        let mut enc = ctx.encoder("fx-tv-signal");
        let mut cpass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("fx-tv-signal"),
            timestamp_writes: None,
        });
        cpass.set_pipeline(pass.pipe);
        cpass.set_bind_group(0, &bind, &[]);
        let [x, y, z] = pass.groups.map(|n| n.max(1));
        cpass.dispatch_workgroups(x, y, z);
    }

    fn shift(&mut self, s: &ShiftOp, keep: f32) {
        let mut params = self.params(s.blend as i32, 0, keep);
        let rec = tiled(bytemuck::cast_slice(&s.blocks), &s.tiles, &mut params);
        let rec = list(self.ctx, "fx-tv-signal-blocks", bytemuck::cast_slice(&rec));
        self.stage(Pass {
            pipe: &self.fx.blocks,
            aux: None,
            params,
            rec: Some(&rec),
            order: None,
            groups: self.pixels(),
        });
    }

    fn sort(&mut self, s: &SortOp, keep: f32) {
        const MOST: u32 = 65_535;
        if !fits(self.ctx, s.cells) {
            return;
        }
        let edges = i32::from(s.edge.is_some());
        let mut params = self.params(0, 0, keep);
        params.i[1] = [s.trigger as i32, s.key as i32, s.tie as i32, edges];
        let measures = self.blank();
        self.pass(
            &measures,
            Pass {
                pipe: &self.fx.measure,
                aux: None,
                params,
                rec: None,
                order: None,
                groups: self.pixels(),
            },
        );
        let count = s.stretches.len() as u32;
        let whole = |v: u32| v.min(i32::MAX as u32) as i32;
        params.i[1] = [s.path as i32, s.cell as i32, count as i32, s.lines as i32];
        params.i[2] = [
            s.line_w as i32,
            s.line_h as i32,
            whole(s.shortest),
            whole(s.longest),
        ];
        params.i[3] = [i32::from(s.falling), s.turn as i32, s.show as i32, edges];
        params.f[1] = [s.cos, s.sin, s.centre[0], s.centre[1]];
        params.f[2] = [s.lower, s.upper, s.edge.unwrap_or(0.0), s.progress];
        params.f[3] = [s.middle[0], s.middle[1], 0.0, 0.0];
        let mut rec = s.starts.clone();
        rec.extend_from_slice(bytemuck::cast_slice(&s.stretches));
        let rec = list(
            self.ctx,
            "fx-tv-signal-stretches",
            bytemuck::cast_slice(&rec),
        );
        let order = order_buffer(self.ctx, s.cells);
        let longest = s.stretches.iter().map(|s| s[2]).max().unwrap_or(0);
        let rows = [count.min(MOST), count.div_ceil(MOST)];
        let scratch = work_texture(self.ctx, 1, 1, "fx-tv-signal-lines");
        let pass = |pipe, groups| Pass {
            pipe,
            aux: Some(&measures),
            params,
            rec: Some(&rec),
            order: Some(&order),
            groups,
        };
        let cells = [longest.div_ceil(64), rows[0], rows[1]];
        self.pass(&scratch, pass(&self.fx.cells, cells));
        self.pass(&scratch, pass(&self.fx.lines, [rows[0], rows[1], 1]));
        self.ctx.recycle(scratch);
        self.stage(pass(&self.fx.sorted, self.pixels()));
        self.ctx.recycle(measures);
    }

    fn shapes(&mut self, s: &ShapesOp) {
        let mut params = self.params(s.sets.len() as i32, 0, 0.0);
        let mut shapes: Vec<i32> = Vec::new();
        let tiles = (s.tiles.across * s.tiles.down) as i32;
        for (l, set) in s.sets.iter().enumerate() {
            let first = (shapes.len() / 8) as i32;
            params.i[2 + l] = [first, l as i32 * tiles * 2, set.blend as i32, 0];
            params.f[l] = set.colour;
            shapes.extend_from_slice(bytemuck::cast_slice(&set.shapes));
        }
        let rec = tiled(&shapes, &s.tiles, &mut params);
        let rec = list(self.ctx, "fx-tv-signal-shapes", bytemuck::cast_slice(&rec));
        self.stage(Pass {
            pipe: &self.fx.shapes,
            aux: None,
            params,
            rec: Some(&rec),
            order: None,
            groups: self.pixels(),
        });
    }

    fn blur(&mut self, engine: &FxEngine, b: &BlockBlurOp, keep: f32) {
        let ctx = self.ctx;
        let [l, t, right, bottom] = b.area;
        let (w, h) = (right - l, bottom - t);
        let area = work_texture(ctx, w, h, "fx-tv-signal-area");
        let place = |texture, x, y| wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d { x, y, z: 0 },
            aspect: wgpu::TextureAspect::All,
        };
        ctx.encoder("fx-tv-signal-area").copy_texture_to_texture(
            place(self.picture(), l, t),
            place(&area, 0, 0),
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        let blur = BlurOp {
            radius_px: b.size,
            edge: 1,
            mix: 1.0,
        };
        let soft = engine.blur(ctx, &area, w, h, None, &blur);
        ctx.recycle(area);
        let mut params = self.params(l as i32, t as i32, keep);
        let rec = tiled(bytemuck::cast_slice(&b.rects), &b.tiles, &mut params);
        let rec = list(ctx, "fx-tv-signal-rects", bytemuck::cast_slice(&rec));
        self.stage(Pass {
            pipe: &self.fx.blur,
            aux: Some(&soft),
            params,
            rec: Some(&rec),
            order: None,
            groups: self.pixels(),
        });
        ctx.recycle(soft);
    }

    fn plain(&mut self, pipe: &wgpu::ComputePipeline, params: Params, groups: [u32; 3]) {
        self.stage(Pass {
            pipe,
            aux: None,
            params,
            rec: None,
            order: None,
            groups,
        });
    }

    fn jpeg(&mut self, j: &JpegOp, keep: f32) {
        let mut params = self.params(j.size as i32, j.levels as i32, keep);
        params.i[1] = [j.key.cast_signed(), j.step, 0, 0];
        params.i[2] = [j.lead[0], j.lead[1], j.skip[0], j.skip[1]];
        params.f[0] = [j.damaged, j.detail, 0.0, 0.0];
        let blocks = [
            (self.size[0] + j.lead[0] as u32).div_ceil(j.size),
            (self.size[1] + j.lead[1] as u32).div_ceil(j.size),
            1,
        ];
        self.plain(&self.fx.jpeg, params, blocks);
    }

    fn grain(&mut self, g: &GrainOp) {
        let mut params = self.params(g.layers as i32, g.seed.cast_signed(), 0.0);
        params.i[2] = [g.origin[0], g.origin[1], 0, 0];
        params.f[0] = [g.scale, g.roughness, g.depth, 0.0];
        params.f[1] = [g.colour[0], g.colour[1], g.colour[2], 0.0];
        self.plain(&self.fx.grain, params, self.pixels());
    }

    fn warp(&mut self, rows: &[i32], keep: f32) {
        let rec = list(self.ctx, "fx-tv-signal-warp", bytemuck::cast_slice(rows));
        self.stage(Pass {
            pipe: &self.fx.warp,
            aux: None,
            params: self.params(0, 0, keep),
            rec: Some(&rec),
            order: None,
            groups: self.pixels(),
        });
    }

    fn split(&mut self, channels: &[[i32; 3]; 3], keep: f32) {
        let mut params = self.params(0, 0, keep);
        for (row, c) in params.i[1..].iter_mut().zip(channels) {
            row[..3].copy_from_slice(c);
        }
        self.plain(&self.fx.split, params, self.pixels());
    }
}

impl FxEngine {
    pub fn tv_signal(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        op: &TvSignalOp,
    ) -> wgpu::Texture {
        let mut chain = Chain {
            ctx,
            fx: self.tv_signal.get_or_init(|| TvSignalFx::new(ctx)),
            src,
            cur: None,
            size: [w, h],
            no_list: list(ctx, "fx-tv-signal-no-list", &[]),
            no_order: order_buffer(ctx, 1),
        };
        if let Some(s) = &op.shift {
            chain.shift(s, op.keep.shift);
        }
        if let Some(s) = &op.sort {
            chain.sort(s, op.keep.sort);
        }
        if let Some(s) = &op.shapes {
            chain.shapes(s);
        }
        if let Some(b) = &op.blur {
            chain.blur(self, b, op.keep.blur);
        }
        if let Some(j) = &op.jpeg {
            chain.jpeg(j, op.keep.jpeg);
        }
        if let Some(g) = &op.grain {
            chain.grain(g);
        }
        if let Some(rows) = &op.warp {
            chain.warp(rows, op.keep.warp);
        }
        if let Some(c) = &op.split {
            chain.split(c, op.keep.split);
        }
        chain.cur.unwrap_or_else(|| src.clone())
    }
}
