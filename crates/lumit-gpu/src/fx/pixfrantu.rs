//! Pixfrantu on the card: one kernel a stage, three for the pixel sort, run in
//! the CPU oracle's order. Everything random — the blocks, the
//! shapes, the rectangles, the warp's row offsets — arrives worked out in
//! [`PixfrantuOp`]; the kernels only read it.

use std::sync::OnceLock;

use wgpu::util::DeviceExt;

use crate::GpuContext;

use super::blur::BlurOp;
use super::lens_blur::{bind_layout, Slot};
use super::{work_texture, FxEngine};

/// The pixel sort, as `lumit_core`'s `SortPlan` hands it over, with where
/// each line's cells start (`SortPlan::line_starts`).
#[derive(Debug, Clone, PartialEq)]
pub struct SortOp {
    pub path: u32,
    pub cos: f32,
    pub sin: f32,
    pub centre: [f32; 2],
    pub line_w: u32,
    pub line_h: u32,
    pub cell: u32,
    pub cells_w: u32,
    pub cells_h: u32,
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
    /// How far a cell has gone toward its sorted place, `0..=1`.
    pub progress: f32,
    pub starts: Vec<u32>,
}

/// Compression: block size, the damage key and step, the share damaged, the
/// detail kept and the colour levels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JpegOp {
    pub size: u32,
    pub key: u32,
    pub step: i32,
    pub damaged: f32,
    pub detail: f32,
    pub levels: u32,
}

/// What each stage keeps of the picture it was handed (1 − its Mix).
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
}

/// One set of shapes: its shapes (eight numbers each), premultiplied colour
/// and blend mode.
#[derive(Debug, Clone, PartialEq)]
pub struct ShapeSetOp {
    pub shapes: Vec<[i32; 8]>,
    pub colour: [f32; 4],
    pub blend: u32,
}

/// The shape sets and the tiles that find their shapes.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ShapesOp {
    pub sets: Vec<ShapeSetOp>,
    pub tile: u32,
    pub tiles_x: u32,
    pub tiles_y: u32,
    pub spans: Vec<[i32; 2]>,
    pub entries: Vec<i32>,
}

/// The block blur: size, rectangles `[l, t, r, b)`, and the area blurred.
#[derive(Debug, Clone, PartialEq)]
pub struct BlockBlurOp {
    pub size: f32,
    pub rects: Vec<[i32; 4]>,
    pub area: [u32; 4],
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct PixfrantuOp {
    /// Blocks as `[x, y, w, h, dx, dy, 0, 0]`, and the blend mode.
    pub blocks: Option<(Vec<[i32; 8]>, u32)>,
    pub sort: Option<SortOp>,
    pub shapes: Option<ShapesOp>,
    pub blur: Option<BlockBlurOp>,
    pub jpeg: Option<JpegOp>,
    pub grain: Option<GrainOp>,
    pub warp: Option<Vec<i32>>,
    /// Per channel `[dx, dy, flags]`.
    pub split: Option<[[i32; 3]; 3]>,
    pub keep: Keeps,
}

/// Shape sets one pass draws (the uniform's slots).
pub const SHAPE_SETS: usize = 3;

#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    i: [[i32; 4]; 10],
    f: [[f32; 4]; 8],
}

pub(super) struct PixfrantuFx {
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

pub(super) type LazyPixfrantu = OnceLock<PixfrantuFx>;

impl PixfrantuFx {
    fn new(ctx: &GpuContext) -> Self {
        let module = ctx.effect_shader(
            "fx-pixfrantu",
            concat!(
                include_str!("../fx_blend_core.wgsl"),
                include_str!("../fx_noise_core.wgsl"),
                include_str!("../fx_pixfrantu.wgsl")
            ),
        );
        let layout = bind_layout(
            &ctx.device,
            "fx-pixfrantu",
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
        let pl = ctx.effect_layout("fx-pixfrantu", &[&layout]);
        let pipeline = |entry: &str| ctx.compute_pipeline(entry, Some(&pl), &module, entry);
        Self {
            blocks: pipeline("pf_blocks"),
            measure: pipeline("pf_measure"),
            cells: pipeline("pf_cells"),
            lines: pipeline("pf_lines"),
            sorted: pipeline("pf_sorted"),
            shapes: pipeline("pf_shapes"),
            blur: pipeline("pf_blur"),
            jpeg: pipeline("pf_jpeg"),
            grain: pipeline("pf_grain"),
            warp: pipeline("pf_warp"),
            split: pipeline("pf_split"),
            layout,
        }
    }
}

fn storage(ctx: &GpuContext, label: &str, bytes: &[u8], rw: bool) -> wgpu::Buffer {
    // A binding cannot be empty: a list with nothing in it still gets a slot.
    let pad = [0u8; 32];
    let contents = if bytes.is_empty() { &pad[..] } else { bytes };
    ctx.device
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(label),
            contents,
            usage: if rw {
                wgpu::BufferUsages::STORAGE
            } else {
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST
            },
        })
}

struct Pass<'a> {
    pipe: &'a wgpu::ComputePipeline,
    src: &'a wgpu::Texture,
    aux: &'a wgpu::Texture,
    dst: &'a wgpu::Texture,
    params: Params,
    rec: &'a wgpu::Buffer,
    order: &'a wgpu::Buffer,
    groups: [u32; 3],
}

impl FxEngine {
    fn pixfrantu_pass(&self, ctx: &GpuContext, fx: &PixfrantuFx, pass: Pass<'_>) {
        let ubuf = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-pixfrantu-params"),
                contents: bytemuck::bytes_of(&pass.params),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let view = |t: &wgpu::Texture| t.create_view(&Default::default());
        let (vs, va, vd) = (view(pass.src), view(pass.aux), view(pass.dst));
        let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-pixfrantu"),
            layout: &fx.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&vs),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&va),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&vd),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: ubuf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: pass.rec.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: pass.order.as_entire_binding(),
                },
            ],
        });
        let mut enc = ctx.encoder("fx-pixfrantu");
        {
            let mut cpass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("fx-pixfrantu"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(pass.pipe);
            cpass.set_bind_group(0, &bind, &[]);
            cpass.dispatch_workgroups(
                pass.groups[0].max(1),
                pass.groups[1].max(1),
                pass.groups[2].max(1),
            );
        }
        drop(enc);
    }

    /// Pixfrantu over a linear working texture (premultiplied), returning a new
    /// one of the same size; the stages `op` leaves out are skipped.
    pub fn pixfrantu(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        op: &PixfrantuOp,
    ) -> wgpu::Texture {
        let fx = self.pixfrantu.get_or_init(|| PixfrantuFx::new(ctx));
        let pixels = [w.div_ceil(8), h.div_ceil(8), 1];
        // Stand-ins for the lists a pass does not read. Two of them: one buffer
        // cannot be bound read-only and read-write in the same pass.
        let none = storage(ctx, "fx-pixfrantu-none", &[], false);
        let no_order = storage(ctx, "fx-pixfrantu-no-order", &[], true);
        let size = [w as i32, h as i32, 0, 0];
        let mut cur: Option<wgpu::Texture> = None;
        // Each stage reads the picture so far and hands on a new one; the one
        // it read goes back to the pool unless it is the caller's.
        let stage = |cur: &mut Option<wgpu::Texture>, next: wgpu::Texture| {
            if let Some(old) = cur.replace(next) {
                ctx.recycle(old);
            }
        };
        let blank = |label: &str| work_texture(ctx, w, h, label);

        if let Some((blocks, blend)) = &op.blocks {
            let rec = storage(
                ctx,
                "fx-pixfrantu-blocks",
                bytemuck::cast_slice(blocks),
                false,
            );
            let mut params = Params::default();
            params.i[0] = [w as i32, h as i32, blocks.len() as i32, *blend as i32];
            params.f[7][0] = op.keep.shift;
            let at = cur.as_ref().unwrap_or(src);
            let out = blank("fx-pixfrantu-blocks");
            self.pixfrantu_pass(
                ctx,
                fx,
                Pass {
                    pipe: &fx.blocks,
                    src: at,
                    aux: at,
                    dst: &out,
                    params,
                    rec: &rec,
                    order: &no_order,
                    groups: pixels,
                },
            );
            stage(&mut cur, out);
        }

        if let Some(s) = &op.sort {
            let at = cur.as_ref().unwrap_or(src);
            let edges = i32::from(s.edge.is_some());
            let mut params = Params::default();
            params.i[0] = size;
            params.i[1] = [s.trigger as i32, s.key as i32, s.tie as i32, edges];
            let measures = blank("fx-pixfrantu-measures");
            self.pixfrantu_pass(
                ctx,
                fx,
                Pass {
                    pipe: &fx.measure,
                    src: at,
                    aux: at,
                    dst: &measures,
                    params,
                    rec: &none,
                    order: &no_order,
                    groups: pixels,
                },
            );
            params.i[1] = [
                s.path as i32,
                s.cell as i32,
                s.cells_w as i32,
                s.cells_h as i32,
            ];
            params.i[2] = [
                s.line_w as i32,
                s.line_h as i32,
                s.shortest.min(i32::MAX as u32) as i32,
                s.longest.min(i32::MAX as u32) as i32,
            ];
            params.i[3] = [i32::from(s.falling), s.turn as i32, s.show as i32, edges];
            params.f[1] = [s.cos, s.sin, s.centre[0], s.centre[1]];
            params.f[2] = [s.lower, s.upper, s.edge.unwrap_or(0.0), s.progress];
            params.f[7][0] = op.keep.sort;
            let cells = (*s.starts.last().unwrap_or(&0) as usize).max(1);
            let starts = storage(
                ctx,
                "fx-pixfrantu-starts",
                bytemuck::cast_slice(&s.starts),
                false,
            );
            let order = ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("fx-pixfrantu-order"),
                size: (cells * 8) as u64,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            });
            // The cell and line passes write only `order`; their picture slot
            // takes a pixel.
            let scratch = work_texture(ctx, 1, 1, "fx-pixfrantu-lines");
            self.pixfrantu_pass(
                ctx,
                fx,
                Pass {
                    pipe: &fx.cells,
                    src: at,
                    aux: &measures,
                    dst: &scratch,
                    params,
                    rec: &starts,
                    order: &order,
                    groups: [
                        s.cells_w.div_ceil(64),
                        s.cells_h.min(65_535),
                        s.cells_h.div_ceil(65_535),
                    ],
                },
            );
            self.pixfrantu_pass(
                ctx,
                fx,
                Pass {
                    pipe: &fx.lines,
                    src: at,
                    aux: &measures,
                    dst: &scratch,
                    params,
                    rec: &starts,
                    order: &order,
                    groups: [s.cells_h.min(65_535), s.cells_h.div_ceil(65_535), 1],
                },
            );

            ctx.recycle(scratch);
            let out = blank("fx-pixfrantu-sorted");
            self.pixfrantu_pass(
                ctx,
                fx,
                Pass {
                    pipe: &fx.sorted,
                    src: at,
                    aux: &measures,
                    dst: &out,
                    params,
                    rec: &starts,
                    order: &order,
                    groups: pixels,
                },
            );
            ctx.recycle(measures);
            stage(&mut cur, out);
        }

        if let Some(sh) = &op.shapes {
            for (chunk, sets) in sh.sets.chunks(SHAPE_SETS).enumerate() {
                let cells = (sh.tiles_x * sh.tiles_y) as usize;
                let first_set = chunk * SHAPE_SETS;
                let mut list: Vec<i32> = Vec::new();
                let mut params = Params::default();
                params.i[0] = [w as i32, h as i32, sets.len() as i32, sh.tile as i32];
                for (l, set) in sets.iter().enumerate() {
                    params.i[2 + l] = [(list.len() / 8) as i32, 0, set.blend as i32, 0];
                    params.f[l] = set.colour;
                    for s in &set.shapes {
                        list.extend_from_slice(s);
                    }
                }
                let spans_at = list.len();
                let spans = &sh.spans[first_set * cells..(first_set + sets.len()) * cells];
                for sp in spans {
                    list.extend_from_slice(sp);
                }
                let entries_at = list.len();
                list.extend_from_slice(&sh.entries);
                params.i[1] = [
                    sh.tiles_x as i32,
                    sh.tiles_y as i32,
                    spans_at as i32,
                    entries_at as i32,
                ];
                let rec = storage(
                    ctx,
                    "fx-pixfrantu-shapes",
                    bytemuck::cast_slice(&list),
                    false,
                );
                let at = cur.as_ref().unwrap_or(src);
                let out = blank("fx-pixfrantu-shapes");
                self.pixfrantu_pass(
                    ctx,
                    fx,
                    Pass {
                        pipe: &fx.shapes,
                        src: at,
                        aux: at,
                        dst: &out,
                        params,
                        rec: &rec,
                        order: &no_order,
                        groups: pixels,
                    },
                );
                stage(&mut cur, out);
            }
        }

        if let Some(b) = &op.blur {
            let at = cur.as_ref().unwrap_or(src);
            let [l, t, r, bt] = b.area;
            let (aw, ah) = (r - l, bt - t);
            // Only the area the rectangles need is blurred.
            let area = work_texture(ctx, aw, ah, "fx-pixfrantu-area");
            {
                let mut enc = ctx.encoder("fx-pixfrantu-area");
                enc.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: at,
                        mip_level: 0,
                        origin: wgpu::Origin3d { x: l, y: t, z: 0 },
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::TexelCopyTextureInfo {
                        texture: &area,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::Extent3d {
                        width: aw,
                        height: ah,
                        depth_or_array_layers: 1,
                    },
                );
                drop(enc);
            }
            let soft = self.blur(
                ctx,
                &area,
                aw,
                ah,
                None,
                &BlurOp {
                    radius_px: b.size,
                    edge: 1,
                    mix: 1.0,
                },
            );
            ctx.recycle(area);
            let rec = storage(
                ctx,
                "fx-pixfrantu-rects",
                bytemuck::cast_slice(&b.rects),
                false,
            );
            let mut params = Params::default();
            params.i[0] = [w as i32, h as i32, b.rects.len() as i32, 0];
            params.i[1] = [l as i32, t as i32, 0, 0];
            params.f[7][0] = op.keep.blur;
            let out = blank("fx-pixfrantu-blur");
            self.pixfrantu_pass(
                ctx,
                fx,
                Pass {
                    pipe: &fx.blur,
                    src: at,
                    aux: &soft,
                    dst: &out,
                    params,
                    rec: &rec,
                    order: &no_order,
                    groups: pixels,
                },
            );
            ctx.recycle(soft);
            stage(&mut cur, out);
        }

        if let Some(j) = &op.jpeg {
            let at = cur.as_ref().unwrap_or(src);
            let mut params = Params::default();
            params.i[0] = [w as i32, h as i32, j.size as i32, j.levels as i32];
            params.i[1] = [i32::from_ne_bytes(j.key.to_ne_bytes()), j.step, 0, 0];
            params.f[0] = [j.damaged, j.detail, 0.0, 0.0];
            params.f[7][0] = op.keep.jpeg;
            let out = blank("fx-pixfrantu-jpeg");
            self.pixfrantu_pass(
                ctx,
                fx,
                Pass {
                    pipe: &fx.jpeg,
                    src: at,
                    aux: at,
                    dst: &out,
                    params,
                    rec: &none,
                    order: &no_order,
                    groups: [w.div_ceil(j.size), h.div_ceil(j.size), 1],
                },
            );
            stage(&mut cur, out);
        }

        if let Some(g) = &op.grain {
            let at = cur.as_ref().unwrap_or(src);
            let mut params = Params::default();
            params.i[0] = [
                w as i32,
                h as i32,
                g.layers as i32,
                i32::from_ne_bytes(g.seed.to_ne_bytes()),
            ];
            params.f[0] = [g.scale, g.roughness, g.depth, 0.0];
            params.f[1] = [g.colour[0], g.colour[1], g.colour[2], 0.0];
            let out = blank("fx-pixfrantu-grain");
            self.pixfrantu_pass(
                ctx,
                fx,
                Pass {
                    pipe: &fx.grain,
                    src: at,
                    aux: at,
                    dst: &out,
                    params,
                    rec: &none,
                    order: &no_order,
                    groups: pixels,
                },
            );
            stage(&mut cur, out);
        }
        if let Some(off) = &op.warp {
            let at = cur.as_ref().unwrap_or(src);
            let rec = storage(ctx, "fx-pixfrantu-warp", bytemuck::cast_slice(off), false);
            let mut params = Params::default();
            params.i[0] = size;
            params.f[7][0] = op.keep.warp;
            let out = blank("fx-pixfrantu-warp");
            self.pixfrantu_pass(
                ctx,
                fx,
                Pass {
                    pipe: &fx.warp,
                    src: at,
                    aux: at,
                    dst: &out,
                    params,
                    rec: &rec,
                    order: &no_order,
                    groups: pixels,
                },
            );
            stage(&mut cur, out);
        }

        if let Some(chans) = &op.split {
            let at = cur.as_ref().unwrap_or(src);
            let mut params = Params::default();
            params.i[0] = size;
            for (c, ch) in chans.iter().enumerate() {
                params.i[1 + c] = [ch[0], ch[1], ch[2], 0];
            }
            params.f[7][0] = op.keep.split;
            let out = blank("fx-pixfrantu-split");
            self.pixfrantu_pass(
                ctx,
                fx,
                Pass {
                    pipe: &fx.split,
                    src: at,
                    aux: at,
                    dst: &out,
                    params,
                    rec: &none,
                    order: &no_order,
                    groups: pixels,
                },
            );
            stage(&mut cur, out);
        }

        cur.unwrap_or_else(|| src.clone())
    }
}
