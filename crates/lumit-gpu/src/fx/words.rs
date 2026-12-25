use lumit_budget::{Reservation, Tier};
use wgpu::util::DeviceExt;
use wgpu::BindingResource::TextureView;

use super::lens_blur::{bind_layout, Slot};
use super::{work_texture_as, FxEngine};
use crate::{own_shader::OwnShaders as _, GpuContext};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const KEPT_BYTES: u64 = 64 << 20;

#[derive(Debug, Clone, Copy)]
pub struct WordPicture<'a> {
    pub key: Option<u128>,
    pub px: &'a [[f32; 4]],
    pub size: [u32; 2],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WordTint {
    None,
    Replace([f32; 3]),
    Multiply([f32; 3]),
}

#[derive(Debug, Clone, Copy)]
pub struct WordDraw {
    pub picture: usize,
    pub at: [f32; 2],
    pub anchor: [f32; 2],
    pub shrink: [f32; 2],
    pub turn: [f32; 2],
    pub tint: WordTint,
    pub bounds: [i64; 4],
}

#[derive(Debug, Clone, Copy)]
pub struct WordRegion<'a> {
    pub texture: &'a wgpu::Texture,
    pub threshold: f32,
    pub invert: bool,
    pub luminance: bool,
    pub down: bool,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Word {
    at: [f32; 2],
    anchor: [f32; 2],
    shrink: [f32; 2],
    turn: [f32; 2],
    tint: [f32; 4],
    bounds: [f32; 4],
    size: [f32; 2],
    tinted: u32,
    pad: u32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Frame {
    origin: [f32; 2],
    size: [f32; 2],
    threshold: f32,
    invert: u32,
    luminance: u32,
    down: u32,
}

impl Frame {
    fn new(origin: [f32; 2], size: [f32; 2], region: Option<&WordRegion<'_>>) -> Self {
        Self {
            origin,
            size,
            threshold: region.map_or(0.0, |r| r.threshold),
            invert: region.is_some_and(|r| r.invert).into(),
            luminance: region.is_some_and(|r| r.luminance).into(),
            down: region.is_some_and(|r| r.down).into(),
        }
    }
}

struct Held {
    key: u128,
    texture: wgpu::Texture,
    room: Reservation,
}

struct Words {
    frame: wgpu::BindGroupLayout,
    picture: wgpu::BindGroupLayout,
    draw: wgpu::RenderPipeline,
    keep: wgpu::RenderPipeline,
    held: Vec<Held>,
}

struct Reach {
    layout: wgpu::BindGroupLayout,
    whole: wgpu::ComputePipeline,
    middle: wgpu::ComputePipeline,
}

fn module(ctx: &GpuContext) -> wgpu::ShaderModule {
    ctx.device.own_shader(wgpu::ShaderModuleDescriptor {
        label: Some("fx-words"),
        source: wgpu::ShaderSource::Wgsl(include_str!("../fx_words.wgsl").into()),
    })
}

impl Words {
    fn new(ctx: &GpuContext) -> Self {
        let device = &ctx.device;
        let module = module(ctx);
        let both = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let slots = [(0, Slot::Uniform), (1, Slot::Spans), (2, Slot::Tex)];
        let frame = bind_layout(device, "fx-words", &slots, both);
        let picture = bind_layout(device, "fx-words-picture", &[(0, Slot::Tex)], both);
        let pipeline = |vs, fs, layouts: &[&wgpu::BindGroupLayout], src_factor, dst_factor| {
            let part = wgpu::BlendComponent {
                src_factor,
                dst_factor,
                operation: wgpu::BlendOperation::Add,
            };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(fs),
                layout: Some(
                    &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: Some(fs),
                        bind_group_layouts: layouts,
                        push_constant_ranges: &[],
                    }),
                ),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(vs),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fs),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: FORMAT,
                        blend: Some(wgpu::BlendState {
                            color: part,
                            alpha: part,
                        }),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview: None,
                cache: None,
            })
        };
        use wgpu::BlendFactor::{One, OneMinusSrcAlpha, SrcAlpha, Zero};
        let draw = pipeline(
            "word_vs",
            "word_fs",
            &[&frame, &picture],
            One,
            OneMinusSrcAlpha,
        );
        let keep = pipeline("keep_vs", "keep_fs", &[&frame], Zero, SrcAlpha);
        Self {
            frame,
            picture,
            draw,
            keep,
            held: Vec::new(),
        }
    }

    fn texture(&mut self, ctx: &GpuContext, picture: &WordPicture<'_>) -> Option<wgpu::Texture> {
        if let Some(i) = self.held.iter().position(|h| picture.key == Some(h.key)) {
            let held = self.held.remove(i);
            let texture = held.texture.clone();
            self.held.push(held);
            return Some(texture);
        }
        let [w, h] = picture.size;
        let texture = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("fx-words-picture"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let halfs: Vec<u16> = picture
            .px
            .as_flattened()
            .iter()
            .map(|v| super::common::f16_bits(*v))
            .collect();
        ctx.queue.write_texture(
            texture.as_image_copy(),
            bytemuck::cast_slice(&halfs),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 8),
                rows_per_image: Some(h),
            },
            texture.size(),
        );
        let bytes = crate::texture_bytes(FORMAT, w, h);
        if let Some(key) = picture.key {
            let mut kept: u64 = self.held.iter().map(|h| h.room.bytes()).sum();
            while kept + bytes > KEPT_BYTES && !self.held.is_empty() {
                kept -= self.held.remove(0).room.bytes();
            }
            if let Ok(room) = ctx.ledger().reserve(Tier::Vram, bytes) {
                self.held.push(Held {
                    key,
                    texture: texture.clone(),
                    room,
                });
            }
        }
        Some(texture)
    }
}

impl Reach {
    fn new(ctx: &GpuContext) -> Self {
        let device = &ctx.device;
        let module = module(ctx);
        let layout = bind_layout(
            device,
            "fx-words-reach",
            &[
                (0, Slot::Uniform),
                (2, Slot::Tex),
                (3, Slot::Spans),
                (4, Slot::StorageRw),
            ],
            wgpu::ShaderStages::COMPUTE,
        );
        let laid = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fx-words-reach"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let pipeline = |entry| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&laid),
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let (whole, middle) = (pipeline("reach"), pipeline("middle"));
        Self {
            layout,
            whole,
            middle,
        }
    }
}

fn entry(binding: u32, resource: wgpu::BindingResource<'_>) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry { binding, resource }
}

impl FxEngine {
    pub fn words(
        &self,
        ctx: &GpuContext,
        pictures: &[WordPicture<'_>],
        words: &[WordDraw],
        [x0, y0]: [i64; 2],
        [w, h]: [u32; 2],
        keep: Option<&WordRegion<'_>>,
    ) -> Option<wgpu::Texture> {
        let most = ctx.device.limits().max_texture_dimension_2d;
        let fits = |[w, h]: [u32; 2]| (1..=most).contains(&w) && (1..=most).contains(&h);
        if words.is_empty() || !fits([w, h]) || !pictures.iter().all(|p| fits(p.size)) {
            return None;
        }
        let laid: Vec<Word> = words
            .iter()
            .map(|word| {
                let size = pictures.get(word.picture)?.size;
                let (tint, tinted) = match word.tint {
                    WordTint::None => ([1.0; 3], 0),
                    WordTint::Replace(c) => (c, 1),
                    WordTint::Multiply(c) => (c, 2),
                };
                Some(Word {
                    at: word.at,
                    anchor: word.anchor,
                    shrink: word.shrink,
                    turn: word.turn,
                    tint: [tint[0], tint[1], tint[2], 1.0],
                    bounds: word.bounds.map(|v| v as f32),
                    size: size.map(|v| v as f32),
                    tinted,
                    pad: 0,
                })
            })
            .collect::<Option<_>>()?;
        let mut kit = self
            .take_kept::<Words>()
            .unwrap_or_else(|| Box::new(Words::new(ctx)));
        let views: Option<Vec<_>> = pictures
            .iter()
            .map(|p| Some(kit.texture(ctx, p)?.create_view(&Default::default())))
            .collect();
        let views = views?;
        let device = &ctx.device;
        let buffer = |contents: &[u8], usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-words"),
                contents,
                usage,
            })
        };
        let frame = Frame::new([x0 as f32, y0 as f32], [w as f32, h as f32], keep);
        let frame = buffer(bytemuck::bytes_of(&frame), wgpu::BufferUsages::UNIFORM);
        let list = buffer(bytemuck::cast_slice(&laid), wgpu::BufferUsages::STORAGE);
        let region = keep.map(|r| r.texture.create_view(&Default::default()));
        let shared = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-words"),
            layout: &kit.frame,
            entries: &[
                entry(0, frame.as_entire_binding()),
                entry(1, list.as_entire_binding()),
                entry(2, TextureView(region.as_ref().or(views.first())?)),
            ],
        });
        let groups: Vec<_> = views
            .iter()
            .map(|view| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("fx-words-picture"),
                    layout: &kit.picture,
                    entries: &[entry(0, TextureView(view))],
                })
            })
            .collect();
        let out = work_texture_as(ctx, w, h, FORMAT, "fx-words");
        let view = out.create_view(&Default::default());
        let mut enc = ctx.encoder("fx-words");
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("fx-words"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&kit.draw);
        pass.set_bind_group(0, &shared, &[]);
        let mut from = 0;
        for run in words.chunk_by(|a, b| a.picture == b.picture) {
            let to = from + run.len() as u32;
            pass.set_bind_group(1, groups.get(run.first()?.picture)?, &[]);
            pass.draw(0..6, from..to);
            from = to;
        }
        if keep.is_some() {
            pass.set_pipeline(&kit.keep);
            pass.draw(0..3, 0..1);
        }
        drop(pass);
        drop(enc);
        self.keep(kit);
        Some(out)
    }

    pub fn word_reach(
        &self,
        ctx: &GpuContext,
        region: &WordRegion<'_>,
        bands: &[[f32; 2]],
        middle: bool,
    ) -> Option<Vec<[u32; 2]>> {
        let [w, h] = [region.texture.width(), region.texture.height()];
        let span = if region.down { h } else { w };
        let rows = u32::try_from(bands.len()).ok().filter(|n| *n > 0)?;
        let bytes = u64::from(span) * u64::from(rows) * 8;
        let kit = self
            .take_kept::<Reach>()
            .unwrap_or_else(|| Box::new(Reach::new(ctx)));
        let device = &ctx.device;
        let made = |usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("fx-words-reach"),
                size: bytes,
                usage,
                mapped_at_creation: false,
            })
        };
        use wgpu::BufferUsages as U;
        let (reached, landing) = (
            made(U::STORAGE | U::COPY_SRC),
            made(U::COPY_DST | U::MAP_READ),
        );
        let init = |contents: &[u8], usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-words-reach"),
                contents,
                usage,
            })
        };
        let frame = Frame::new([0.0; 2], [w as f32, h as f32], Some(region));
        let frame = init(bytemuck::bytes_of(&frame), U::UNIFORM);
        let list = init(bytemuck::cast_slice(bands), U::STORAGE);
        let view = region.texture.create_view(&Default::default());
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-words-reach"),
            layout: &kit.layout,
            entries: &[
                entry(0, frame.as_entire_binding()),
                entry(2, TextureView(&view)),
                entry(3, list.as_entire_binding()),
                entry(4, reached.as_entire_binding()),
            ],
        });
        {
            let mut enc = ctx.encoder("fx-words-reach");
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_pipeline(if middle { &kit.middle } else { &kit.whole });
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(span.div_ceil(64), rows, 1);
            drop(pass);
            enc.copy_buffer_to_buffer(&reached, 0, &landing, 0, bytes);
        }
        self.keep(kit);
        ctx.flush();
        crate::device::read_buffer(ctx, ("word-reach", w, h, rows, middle), &landing)
    }
}
