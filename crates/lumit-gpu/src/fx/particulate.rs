//! Particulate's GPU passes (docs/08 §3.86; docs/impl/particulate.md §5–§7):
//! evaluate, compact, draw.
//!
//! Nothing here does arithmetic on a parameter: every value arrives already
//! reduced by `lumit_core::fx::effects::particulate`'s own `packed`, so the CPU
//! reference and this path multiply by numbers that came from one expression.
//!
//! **Why it is four passes and not one.** A particle system's output is
//! *variable length* — how many are alive is not known until they have all been
//! asked — and a GPU cannot append to a list without either atomics or a
//! prefix sum. Atomics would make the order of the compacted stream depend on
//! which workgroup arrived first, which would make `id` order a scheduling
//! artefact and two renders of one frame able to disagree. So: count, scan,
//! place. Deterministic by construction (particulate.md §5).

pub(super) mod pipelines;
use crate::{stop, GpuContext};

use super::particulate_params::ParticulateParams;
use super::{work_texture, FxEngine};

/// The evaluate passes' workgroup width: one thread per candidate, and the
/// same 64 the kernel declares.
pub(super) const EVAL_WORKGROUP: u32 = 64;

/// `max_compute_workgroups_per_dimension` as **every** device guarantees it.
///
/// The context asks for `wgpu::Limits::default()`, so this is not a number to
/// look up on the adapter — it is the number the device was opened with, and a
/// dispatch past it is a validation error on the best card there is.
const MAX_WORKGROUPS_PER_DIM: u32 = 65_535;

/// The most births one frame's window may record before the oldest are let go.
///
/// Dropping candidates *older* than this changes nothing the cap rule would not
/// already have dropped: what survives an overload is the newest `cap`, and there
/// are four times that many newer candidates still in play.
///
/// **Why it is this number and not a round one.** [`ParticulatePass::evaluate`]
/// dispatches one workgroup per 64 candidates, and past the limit the device
/// rejects the dispatch: the failed compute pass invalidates the encoder, so the
/// draw that follows it cannot begin either.
///
/// So the ceiling is the *dispatch* limit, and the memory budget follows from
/// it rather than the other way round: 65 535 × 64 candidates is 4 194 240, or
/// about sixteen megabytes of flags.
pub const MAX_CANDIDATES: u64 = (MAX_WORKGROUPS_PER_DIM as u64) * (EVAL_WORKGROUP as u64);

/// One resolved Particulate. Mirrors `lumit_core::fx::points::PointsParams`,
/// `DrawStyle` and the threaded schedule, flattened to the numbers the kernel
/// reads — every distance in **raster** pixels, as the resolve step left them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParticulateOp<'a> {
    pub emitter_pos: [f32; 3],
    /// The Line/Ellipse/Rectangle extents.
    pub emitter_wh: [f32; 2],
    /// The Point/Ellipse/Rectangle extent through the layer's plane.
    pub emitter_depth: f32,
    pub emitter_angle_deg: f32,
    pub direction_deg: f32,
    /// Launch elevation out of the layer's plane, degrees.
    pub direction_z_deg: f32,
    pub spread_deg: f32,
    /// The elevation's own cone, degrees.
    pub spread_z_deg: f32,
    pub speed: f32,
    /// `0..=1`.
    pub speed_jitter: f32,
    /// The `EmitterShape` code: 0 Point, 1 Line, 2 Ellipse, 3 Rectangle,
    /// 4 Mask path, 5 and 6 the outlines, 7 Box, 8 Sphere, 9 Layer.
    pub shape: u32,
    pub seed: u32,
    /// The most particles to **draw**: Max particles, halved once per
    /// degradation rung.
    pub cap: u32,
    pub life: f32,
    /// `0..=1`.
    pub life_jitter: f32,
    pub size: f32,
    /// `0..=1`.
    pub size_jitter: f32,
    pub rotation_deg: f32,
    pub rotation_jitter_deg: f32,
    pub spin_deg: f32,
    pub align_to_motion: bool,
    /// Scene-linear RGBA at birth and at death.
    pub colour: [f32; 4],
    pub end_colour: [f32; 4],
    /// The air's own speed on all three axes.
    pub wind: [f32; 3],
    pub gravity: f32,
    pub drag: f32,
    pub turbulence: f32,
    pub turbulence_scale: f32,
    pub turbulence_speed: f32,
    /// The **fixed** central-difference step the turbulence speed is read at,
    /// so one frame key names one picture whatever raster is previewing.
    pub eps: f32,
    /// The comp frame's length in seconds of layer time.
    pub dt: f32,
    /// One entry per recorded frame plus a closing one: `[birth offset,
    /// bit pattern of (t − that frame's start) in seconds, the frame's first
    /// birth index low and high]`. The steady flow's frames come first and
    /// then the bursts'. The subtraction is the host's, in `f64`, so the small
    /// age never has to be recovered from inside a large clock.
    pub frames: &'a [[u32; 4]],
    pub candidates: u32,
    /// The baked tables, 257 entries each: size, opacity, then any colour ramp.
    pub curves: &'a [f32],
    /// The mask path as `(x, y, arc length, unused)` per vertex, empty for any other shape.
    pub path: &'a [[f32; 4]],
    pub path_total: f32,
    /// Streak length in seconds, zero in every other mode, and how far on the head is.
    pub tail_seconds: f32,
    pub tail_lead: f32,
    /// `0..=1`.
    pub feather: f32,
    /// The host Mix, `0..=1`, folded into the particle's own coverage.
    pub mix: f32,
    /// The `RenderMode` code: 0 Disc, 1 Sprite, 2 Streak. **An unset Sprite
    /// arrives as Disc** — the host resolves the fallback so the kernel has one
    /// less branch (particulate.md §2).
    pub mode: u32,
    /// Where the composition's camera puts a particle off the layer's plane:
    /// a row-major 3×4 already scaled to **this raster**, or `None` on a 2D
    /// layer and every project saved before the axis existed. `None` is not
    /// "the identity matrix" — the kernel takes a
    /// different branch and touches the position's bits not at all, which is
    /// what makes the flat picture bit-identical rather than nearly so.
    pub projection: Option<[[f32; 4]; 3]>,
    /// The `Edge` code: 0 None, 1 Kill, 2 Wrap. The frame is the target.
    pub edge: u32,
    /// How far past the frame a particle goes before the edge acts, px.
    pub margin: f32,
    /// The `Drive` codes for size, opacity and colour: 0 Age, 1 Speed,
    /// 2 Random.
    pub drives: [u32; 3],
    /// The speeds, px per second, a Speed drive reads as its two ends.
    pub speed_range: [f32; 2],
    /// The Density layer's picture births follow, in this raster, or `None`
    /// for births spread evenly over the emitter.
    pub density: Option<&'a wgpu::Texture>,
    /// How particles combine where they overlap: an index into
    /// `lumit_core::model::BlendMode::ALL`, 0 being Normal.
    pub blend: u32,
    /// The particles a simulation got to, which then stand in for the schedule.
    pub sim: Option<super::particulate_sim::SimView<'a>>,
    pub sprite_frames: super::sprite_atlas::SpriteFrames,
}

/// [`ParticulateOp::blend`]'s Add, the one mode besides Normal the card's own
/// blending draws exactly.
pub(super) const BLEND_ADD: u32 = 6;

pub(super) fn draw_pass<'e>(
    enc: &'e mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    load: wgpu::LoadOp<wgpu::Color>,
) -> wgpu::RenderPass<'e> {
    enc.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("fx-particulate-draw"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            resolve_target: None,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    })
}

/// Bytes a particle takes in the tiles' copy of it: five rows of four.
const PREP_BYTES: u64 = 5 * 16;

/// The tiles' side, px, the same 16 the kernel declares, before
/// [`tile_scale`].
const TILE: u32 = 16;

/// The most (tile, particle) pairs the tiles sort for a cap of `cap`: room
/// for every particle to reach sixteen tiles, and never less than a million,
/// so a thousand sprites each across a thousand tiles still fit. Two million
/// at the most, which is sixteen megabytes each way and a dispatch of 8 192
/// blocks. Past it the oldest particles are left off the layer, the cap rule
/// again.
pub(super) fn pair_max(cap: u32) -> u32 {
    cap.saturating_mul(16)
        .clamp(1 << 20, 1 << 21)
        .next_multiple_of(SCAN_BLOCK)
}

pub(super) const SCAN_HEAD: u32 = 16;

/// How many 16 px steps a tile's side is, so a frame has fewer tiles than
/// the sort's sixteen bits can name.
pub(super) fn tile_scale(w: u32, h: u32) -> u32 {
    let mut m = 1;
    while m < 64 && w.div_ceil(TILE * m) * h.div_ceil(TILE * m) >= 0xffff {
        m *= 2;
    }
    m
}

/// How many numbers the tiles' `scan` holds: a particle's count each, the
/// sort's digit counts, or two words a tile, whichever is most.
pub(super) fn scan_len(cap: u32, w: u32, h: u32) -> u32 {
    let side = TILE * tile_scale(w, h);
    let tiles = w.div_ceil(side) * h.div_ceil(side);
    cap.max(pair_max(cap)).max(tiles * 2)
}

/// The scan's block width — the same 256 the kernel declares.
pub(super) const SCAN_BLOCK: u32 = 256;

/// Words of stream per particle: position 3, speed 3, age, life, size,
/// rotation, colour 2 (half pairs), id 2, and the draw's own tail 3.
pub(super) const STREAM_WORDS: u64 = 19;

impl FxEngine {
    /// A clear picture of `w` by `h`: what a Particulate with Composite on
    /// original off draws over in place of its layer's picture. Cleared
    /// explicitly, as a pooled working texture holds whatever it last held.
    pub fn particulate_clear(&self, ctx: &GpuContext, w: u32, h: u32) -> wgpu::Texture {
        let out = super::overwrite_texture(ctx, w, h, "fx-particulate-clear");
        let view = out.create_view(&Default::default());

        let mut enc = ctx.encoder("fx-particulate-clear");
        drop(draw_pass(
            &mut enc,
            &view,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
        ));
        drop(enc);
        out
    }

    /// `sprite` is the Sprite layer's rendered picture, `None` in every
    /// other mode **and** when the row is unset — in which case `op.mode` is
    /// already Disc, because a render mode must always draw something.
    pub fn particulate(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        sprite: Option<&wgpu::Texture>,
        op: &ParticulateOp<'_>,
    ) -> wgpu::Texture {
        let out = work_texture(ctx, w, h, "fx-particulate-out");
        {
            // The input, unchanged, is what a frame with no live particle looks
            // like — so the copy happens first and every early return below is
            // the effect's honest passthrough.
            ctx.fills(&out, w, h, &[src]);
            let mut enc = ctx.encoder("fx-particulate-copy");
            enc.copy_texture_to_texture(
                src.as_image_copy(),
                out.as_image_copy(),
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
        }
        let Some(pass) =
            self.particulate_prepare(ctx, src, (w, h), sprite, op, laid(op, (w, h), 1.0, None))
        else {
            return out;
        };
        let view = out.create_view(&Default::default());
        let mut enc = ctx.encoder("fx-particulate");
        pass.evaluate(self, &mut enc);
        if op.blend == 0 {
            drop(enc);
            pass.lay(ctx, |enc, at, _| {
                let mut rp = draw_pass(enc, &view, wgpu::LoadOp::Load);
                rp.set_pipeline(&self.particulate.draw);
                rp.set_bind_group(0, &pass.empty, &[]);
                rp.set_bind_group(1, &pass.draw_bind, &[]);
                rp.draw_indirect(&pass.args, at);
            });
            return out;
        }
        // Any other mode: the particles meet each other on a clear layer of
        // their own, which then goes over the picture as one.
        let blend = &self.particulate.blend;
        let add = op.blend == BLEND_ADD;
        let layer = if add {
            let layer = super::overwrite_texture(ctx, w, h, "fx-particulate-layer");
            let layer_view = layer.create_view(&Default::default());
            drop(enc);
            pass.lay(ctx, |enc, at, first| {
                let load = if first {
                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                } else {
                    wgpu::LoadOp::Load
                };
                let mut rp = draw_pass(enc, &layer_view, load);
                rp.set_pipeline(&blend.draw_add);
                rp.set_bind_group(0, &pass.empty, &[]);
                rp.set_bind_group(1, &pass.draw_bind, &[]);
                rp.draw_indirect(&pass.args, at);
            });
            enc = ctx.encoder("fx-particulate");
            layer
        } else {
            self.particulate_tiles(
                ctx,
                &mut enc,
                [&pass.empty, &pass.draw_bind],
                &pass.args,
                w,
                h,
                op.cap,
                None,
            )
        };
        let finish_bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-particulate-finish-bind"),
            layout: &blend.finish_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 6,
                resource: wgpu::BindingResource::TextureView(
                    &layer.create_view(&Default::default()),
                ),
            }],
        });
        let mut rp = draw_pass(&mut enc, &view, wgpu::LoadOp::Load);
        rp.set_pipeline(&blend.finish);
        rp.set_bind_group(0, &pass.empty, &[]);
        rp.set_bind_group(1, &pass.empty, &[]);
        rp.set_bind_group(2, &finish_bind, &[]);
        rp.draw(0..3, 0..1);
        drop(rp);
        drop(enc);
        if add {
            ctx.recycle(layer);
        }
        out
    }

    /// Every mode but Normal and Add reads the colour already there, which
    /// the card's blending cannot, so the tiles work it out (the kernel's
    /// Particle blend section), into a layer of the particles' own.
    ///
    /// `groups` are the empty group and the draw's, `args` the indirect
    /// draw's arguments, and `base` what the layer starts from (clear when
    /// `None`).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn particulate_tiles(
        &self,
        ctx: &GpuContext,
        enc: &mut wgpu::CommandEncoder,
        groups: [&wgpu::BindGroup; 2],
        args: &wgpu::Buffer,
        w: u32,
        h: u32,
        cap: u32,
        base: Option<&wgpu::Texture>,
    ) -> wgpu::Texture {
        let blend = &self.particulate.blend;
        let tiles = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("fx-particulate-tiles"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let storage = |label: &str, bytes: u64| {
            ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: bytes.max(4),
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            })
        };
        let side = TILE * tile_scale(w, h);
        let (tx, ty) = (w.div_ceil(side), h.div_ceil(side));
        let most = pair_max(cap);
        let len = scan_len(cap, w, h);
        let prep = storage("fx-particulate-prep", u64::from(cap) * PREP_BYTES);
        let pairs_a = storage("fx-particulate-pairs-a", u64::from(most) * 8);
        let pairs_b = storage("fx-particulate-pairs-b", u64::from(most) * 8);
        let scan = storage(
            "fx-particulate-scan",
            (u64::from(SCAN_HEAD) + u64::from(len) + u64::from(len.div_ceil(SCAN_BLOCK))) * 4,
        );
        let tiles_view = tiles.create_view(&Default::default());
        // No base is one clear pixel, which the kernel reads only at the
        // corner: a new texture reads as nought.
        let clear;
        let base = match base {
            Some(base) => base,
            None => {
                clear = ctx.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("fx-particulate-tiles-clear"),
                    size: wgpu::Extent3d {
                        width: 1,
                        height: 1,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba16Float,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                });
                &clear
            }
        };
        let base_view = base.create_view(&Default::default());
        let bind = |src: &wgpu::Buffer, dst: &wgpu::Buffer| {
            ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fx-particulate-tiles-bind"),
                layout: &blend.tiles_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: args.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: prep.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&tiles_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: src.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: dst.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: scan.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 7,
                        resource: wgpu::BindingResource::TextureView(&base_view),
                    },
                ],
            })
        };
        // The sort's first pass reads `pairs_a` into `pairs_b` and the second
        // reads it back, so the tiles read `pairs_a` too.
        let (f, b) = (&bind(&pairs_a, &pairs_b), &bind(&pairs_b, &pairs_a));
        let particles = cap.div_ceil(EVAL_WORKGROUP);
        let numbers = len.div_ceil(SCAN_BLOCK);
        let pairs = most.div_ceil(SCAN_BLOCK);
        let t = &blend.tiles;
        let steps = [
            (f, &t.prep, particles, 1),
            (f, &t.scan_block, numbers, 1),
            (f, &t.scan_sums, 1, 1),
            (f, &t.scan_add, numbers, 1),
            (f, &t.emit, particles, 1),
            (f, &t.hist_lo, pairs, 1),
            (f, &t.scan_block, numbers, 1),
            (f, &t.scan_sums, 1, 1),
            (f, &t.scan_add, numbers, 1),
            (f, &t.place_lo, pairs, 1),
            (b, &t.hist_hi, pairs, 1),
            (b, &t.scan_block, numbers, 1),
            (b, &t.scan_sums, 1, 1),
            (b, &t.scan_add, numbers, 1),
            (b, &t.place_hi, pairs, 1),
            (f, &t.ranges_clear, (tx * ty).div_ceil(SCAN_BLOCK), 1),
            (f, &t.ranges, pairs, 1),
            (f, &t.tile, tx, ty),
        ];
        let mut cp = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("fx-particulate-tiles"),
            timestamp_writes: None,
        });
        cp.set_bind_group(0, groups[0], &[]);
        cp.set_bind_group(1, groups[1], &[]);
        for (group, pipeline, x, y) in steps {
            cp.set_bind_group(2, group, &[]);
            cp.set_pipeline(pipeline);
            cp.dispatch_workgroups(x, y, 1);
        }
        drop(cp);
        tiles
    }

    /// The compacted stream itself, read back to the host — the **oracle hook**
    /// (docs/08 §1.6), and what PS7's goldens will pin.
    ///
    /// Runs the evaluate and compaction passes and nothing else, then maps the
    /// stream buffer. It has `readback_linear_f32`'s shape and its reason: a
    /// test that can only see pixels can only hold the *picture* to the CPU
    /// reference, and points-stream.md §3.2 asks a stricter question of the
    /// numbers — ≤ 2 ULP, because a consumer reads them as data and data has no
    /// perceptual tolerance.
    ///
    /// Answers the live count and the stream's words; `None` when the device
    /// would not give them back.
    pub fn particulate_stream(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        op: &ParticulateOp<'_>,
    ) -> Option<(u32, Vec<u32>)> {
        let pass = self.particulate_prepare(ctx, src, (w, h), None, op, 0.0)?;
        let stream_bytes = u64::from(op.cap) * STREAM_WORDS * 4;
        let staging = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fx-particulate-readback"),
            size: stream_bytes + 16,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        {
            let mut enc = ctx.encoder("fx-particulate-eval");
            pass.evaluate(self, &mut enc);
            enc.copy_buffer_to_buffer(&pass.args, 0, &staging, 0, 16);
            enc.copy_buffer_to_buffer(&pass.stream, 0, &staging, 16, stream_bytes);
        }
        ctx.flush();
        // The browser build answers with the stream an earlier frame left.
        let words: Vec<u32> =
            crate::device::read_buffer(ctx, ("particulate", op.cap, w, h), &staging)?;
        // Word 1 of the indirect arguments is the instance count: how many
        // particles the cap rule left standing.
        let count = *words.get(1)?;
        Some((count, words.get(4..)?.to_vec()))
    }

    /// Everything one Particulate pass needs bound, or `None` when there is
    /// nothing to draw — no candidates, no capacity, or a Mix of nothing, each
    /// of which leaves the input picture exactly as it was.
    pub(super) fn particulate_prepare(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        (w, h): (u32, u32),
        sprite: Option<&wgpu::Texture>,
        op: &ParticulateOp<'_>,
        each: f64,
    ) -> Option<ParticulatePass> {
        use wgpu::util::DeviceExt;
        // **The dispatch can never be illegal**, whatever a caller hands over
        // (docs/14 §4). Every in-tree caller trims its schedule to
        // [`MAX_CANDIDATES`] before it gets here, so this cannot fire today; it
        // is the crate boundary's own answer to the question the trim answers
        // upstream, because a `lumit-gpu` entry point that faults the device on
        // some input is a fault in `lumit-gpu`. Keeping the oldest candidates
        // draws the wrong particles — the cap rule keeps the *newest* — but a
        // wrong frame is recoverable and an invalidated encoder is not.
        let candidates = op.candidates.min(MAX_CANDIDATES as u32);
        let cap = op.cap;
        let scheduled = candidates > 0 && op.frames.len() >= 2;
        if !(scheduled || op.sim.is_some()) || cap == 0 || op.mix <= 0.0 {
            return None;
        }
        let blocks = candidates.div_ceil(SCAN_BLOCK);
        let sprite_size = sprite.map_or((1.0, 1.0), |t| (t.width() as f32, t.height() as f32));
        let most = if op.sim.is_some() {
            cap
        } else {
            candidates.min(cap)
        };
        let pile = if ctx
            .device
            .features()
            .contains(wgpu::Features::INDIRECT_FIRST_INSTANCE)
        {
            let fewest = f64::from(most.div_ceil(MOST_PILES));
            (super::points_draw::pile(ctx) / each.max(1.0)).clamp(fewest, f64::from(most)) as u32
        } else {
            most
        };
        let piles = most.div_ceil(pile);
        let mut u = ParticulateParams::of(op, (w, h), sprite_size, candidates);
        u.pile = pile;
        let ubuf = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-particulate-params"),
                contents: bytemuck::bytes_of(&u),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let frames_buf = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-particulate-frames"),
                contents: bytemuck::cast_slice(op.frames),
                usage: wgpu::BufferUsages::STORAGE,
            });
        // A storage binding cannot be empty, so an absent path is one dead
        // vertex nothing reads — `path_len` under two is the no-op the kernel
        // checks, never the buffer's length.
        let path_data: &[[f32; 4]] = if op.path.is_empty() {
            &[[0.0; 4]]
        } else {
            op.path
        };
        let path_buf = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-particulate-path"),
                contents: bytemuck::cast_slice(path_data),
                usage: wgpu::BufferUsages::STORAGE,
            });
        let curves_buf = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-particulate-curves"),
                contents: bytemuck::cast_slice(op.curves),
                usage: wgpu::BufferUsages::STORAGE,
            });
        let scratch = |label: &str, words: u64| {
            ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: words.max(1) * 4,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            })
        };
        let ranks = scratch("fx-particulate-ranks", u64::from(candidates));
        let sums = scratch("fx-particulate-blocks", u64::from(blocks) + 1);
        // **The declared peak scratch** (docs/13 §6): the cap *is* the budget,
        // which is why Max particles is a parameter and not a guess.
        let stream = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fx-particulate-stream"),
            size: u64::from(cap) * STREAM_WORDS * 4,
            // COPY_SRC so the §1.6 oracle can read the stream back
            // (`particulate_stream`). It costs an allocation flag and buys the
            // only test that can hold these numbers to two ULP.
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let args = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fx-particulate-args"),
            size: if piles > 1 {
                16 * (u64::from(piles) + 1)
            } else {
                16
            },
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::INDIRECT
                | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-particulate-bind"),
            layout: &self.particulate.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: ubuf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: frames_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: curves_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: path_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: ranks.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: sums.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: stream.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: args.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 8,
                    resource: wgpu::BindingResource::TextureView(
                        &op.density.unwrap_or(src).create_view(&Default::default()),
                    ),
                },
            ],
        });
        let draw_bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-particulate-draw-bind"),
            layout: &self.particulate.draw_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: ubuf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: stream.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(
                        &sprite.unwrap_or(src).create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(
                        &src.create_view(&Default::default()),
                    ),
                },
            ],
        });
        let empty = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-particulate-empty"),
            layout: &self.particulate.empty_layout,
            entries: &[],
        });
        Some(ParticulatePass {
            bind,
            draw_bind,
            sim: op.sim.as_ref().map(|view| self.sim_out_bind(ctx, view)),
            cap,
            empty,
            stream,
            args,
            piles,
            candidates,
            blocks,
            // The buffers the bind group points at, held so they outlive it.
            _keep: [ubuf, frames_buf, curves_buf, path_buf, ranks, sums],
        })
    }
}

const MOST_PILES: u32 = 1024;

pub(super) struct ParticulatePass {
    bind: wgpu::BindGroup,
    pub(super) draw_bind: wgpu::BindGroup,
    sim: Option<wgpu::BindGroup>,
    cap: u32,
    pub(super) empty: wgpu::BindGroup,
    pub(super) stream: wgpu::Buffer,
    pub(super) args: wgpu::Buffer,
    piles: u32,
    candidates: u32,
    blocks: u32,
    _keep: [wgpu::Buffer; 6],
}

pub(super) fn laid(
    op: &ParticulateOp<'_>,
    (w, h): (u32, u32),
    scale: f32,
    lens: Option<([f32; 3], f32)>,
) -> f64 {
    let (w, h) = (f64::from(w), f64::from(h));
    let near = match op.projection {
        None => 1.0,
        Some([_, _, m]) => {
            let at = op.emitter_pos;
            let depth = m[0] * at[0] + m[1] * at[1] + m[2] * at[2] + m[3];
            if depth <= 1e-4 {
                return w * h;
            }
            2.0 / f64::from(depth)
        }
    };
    let curve = op.curves.iter().take(super::colour::CURVE_TABLE);
    let curve = curve.fold(0.0f32, |most, c| most.max(*c));
    let size = f64::from(op.size * (1.0 + op.size_jitter) * curve * scale) * near;
    let blur = lens.map_or(0.0, |([x, zoom, focus], k)| {
        f64::from(x) * (f64::from(zoom) + f64::from(focus.abs() * k) * near)
    });
    let wide = size + 2.0 * blur + 2.0;
    let long = if op.tail_seconds > 0.0 {
        wide + w.hypot(h)
    } else {
        wide
    };
    (wide * long).min(w * h)
}

impl ParticulatePass {
    pub(super) fn lay(
        &self,
        ctx: &GpuContext,
        draw: impl Fn(&mut wgpu::CommandEncoder, u64, bool),
    ) {
        for i in 0..self.piles {
            if i > 0 {
                ctx.flush();
                if stop::stopping() {
                    stop::cut_short(true);
                    return;
                }
            }
            let at = if self.piles > 1 { i + 1 } else { 0 };
            let mut enc = ctx.encoder("fx-particulate-draw");
            draw(&mut enc, 16 * u64::from(at), i == 0);
        }
    }

    /// Count, scan, place — the three kernels, in the one order that makes a
    /// compacted slot a function of the birth index rather than of which
    /// workgroup arrived first.
    pub(super) fn evaluate(&self, fx: &FxEngine, enc: &mut wgpu::CommandEncoder) {
        let mut cp = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("fx-particulate-evaluate"),
            timestamp_writes: None,
        });
        cp.set_bind_group(0, &self.bind, &[]);
        if let Some(out) = &self.sim {
            fx.sim_out_pass(&mut cp, &self.empty, out, self.cap);
            return;
        }
        cp.set_pipeline(&fx.particulate.alive);
        cp.dispatch_workgroups(self.candidates.div_ceil(EVAL_WORKGROUP), 1, 1);
        cp.set_pipeline(&fx.particulate.scan);
        cp.dispatch_workgroups(self.blocks, 1, 1);
        cp.set_pipeline(&fx.particulate.blocks);
        cp.dispatch_workgroups(1, 1, 1);
        cp.set_pipeline(&fx.particulate.scatter);
        cp.dispatch_workgroups(self.candidates.div_ceil(EVAL_WORKGROUP), 1, 1);
    }
}
