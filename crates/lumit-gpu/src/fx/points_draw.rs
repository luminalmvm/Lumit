//! The generic points draw: a host-built set of points through
//! Particulate's own instanced quad.
//!
//! Working the points out on the host and posting the answers costs less than a
//! compute pass would, and the points a generator *draws* are, bit for bit, the
//! points its CPU reference evaluated, so the two cannot drift.

use crate::{stop, GpuContext};

use super::{
    particulate, particulate::STREAM_WORDS, particulate_params::ParticulateParams, work_texture,
    FxEngine,
};

const PILE_SHARED: f64 = (1u64 << 26) as f64;
const PILE_DISCRETE: f64 = (1u64 << 29) as f64;

struct Ready {
    empty: wgpu::BindGroup,
    draw: wgpu::BindGroup,
    count: u32,
    piles: Vec<(u32, f64)>,
}

fn covered(pt: &DrawPoint, op: &PointsDrawOp<'_>, fit: &SpriteFit, (w, h): (f64, f64)) -> f64 {
    let seen = |at: [f32; 3]| match op.projection {
        None => [at[0], at[1], 1.0],
        Some(rows) => {
            let [x, y, w] = rows.map(|r| r[0] * at[0] + r[1] * at[1] + r[2] * at[2] + r[3]);
            if w <= 1e-4 {
                [at[0], at[1], 0.0]
            } else {
                [x / w, y / w, 1.0 / w]
            }
        }
    };
    let (head, tail) = (seen(pt.position), seen(pt.tail));
    let size = f64::from(pt.size) * f64::from(head[2]);
    if size <= 0.0 {
        return 0.0;
    }
    let run = if op.mode == 1 {
        0.0
    } else {
        f64::from((head[0] - tail[0]).hypot(head[1] - tail[1]))
    };
    let side = |k: usize| size * f64::from((pt.stretch[k] * fit.unit[k].max(1.0)).abs().max(1.0));
    ((side(0) + run + 2.0) * (side(1) + 2.0)).min(w * h)
}

fn piles(
    points: &[DrawPoint],
    op: &PointsDrawOp<'_>,
    fit: &SpriteFit,
    size: (f64, f64),
    most: f64,
) -> Vec<(u32, f64)> {
    let count = points.len() as u32;
    let whole = f64::from(count) * size.0 * size.1;
    if whole <= most {
        return vec![(count, whole)];
    }
    let mut piles = Vec::new();
    let mut laid = 0.0;
    for (i, pt) in points.iter().enumerate() {
        let px = covered(pt, op, fit, size);
        if laid + px > most && laid > 0.0 {
            piles.push((i as u32, laid));
            laid = 0.0;
        }
        laid += px;
    }
    piles.push((count, laid));
    piles
}

/// **Which picture-derived field a point is put to a vote against**, in the
/// vertex stage.
///
/// A refused point is given no size, which draws nothing at all, rather than
/// being compacted away, because the picture is the only thing the pass makes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FieldTest {
    /// Every point stands. Particulate's were decided by the compaction, and a
    /// generator's set is its set.
    None,
    /// **Scatter's**: the alpha under the point, optionally inverted so
    /// the points land where the alpha is *not*.
    Alpha { invert: bool },
    /// **Emit from image's**: the unpremultiplied luminance under the
    /// point, remapped so `threshold` is no chance at all and full white is
    /// every chance.
    Luma { threshold: f32 },
}

impl FieldTest {
    /// The kernel's own mode code — the `FIELD_*` constants of
    /// `fx_particulate.wgsl`, which this enum is the twin of.
    #[must_use]
    pub fn mode(self) -> u32 {
        match self {
            FieldTest::None => 0,
            FieldTest::Alpha { .. } => 1,
            FieldTest::Luma { .. } => 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawPoint {
    /// px in the layer's three axes, **unprojected** — the camera is
    /// applied in the vertex stage, as it is for a particle.
    pub position: [f32; 3],
    /// Diameter, px.
    pub size: f32,
    /// Radians.
    pub rotation: f32,
    /// Premultiplied scene-linear RGBA.
    pub colour: [f32; 4],
    /// The point's index in its generator's own ordering — the stream's `id`,
    /// and what Scatter's acceptance die is drawn against in the vertex stage.
    pub id: u32,
    /// Where the capsule runs back to, px in the same three axes. The
    /// **head** for a plain dot, which is what makes a disc a streak of no
    /// length and lets one kernel serve both without a branch.
    pub tail: [f32; 3],
    /// How far the size is stretched across and down, in the point's own
    /// turned frame. `[1, 1]` is unstretched.
    pub stretch: [f32; 2],
    pub age: f32,
    pub life: f32,
}

/// How a sprite sits on its point, the twin of
/// `lumit_core::fx::points::raster::SpriteFit`. The default is what Particulate
/// stamps: a square of the point's size with the whole picture across it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpriteFit {
    /// The stamp's width and height, as multiples of the point's size.
    pub unit: [f32; 2],
    /// The place on the stamp that sits on the point, 0 to 1 from its top
    /// left corner. The stamp turns about it.
    pub anchor: [f32; 2],
    /// How many times the picture's width and height the stamp is. Above 1
    /// leaves the stamp empty round the picture, below 1 cuts the picture off.
    pub uv: [f32; 2],
    /// Corner radius, px on the stamp of a point whose size is 100.
    pub corner: f32,
    pub frames: super::sprite_atlas::SpriteFrames,
    pub part: Option<Part>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Part {
    pub at: [i32; 2],
    pub size: [u32; 2],
    pub of: [u32; 2],
}

impl Part {
    #[must_use]
    pub fn fitted(self, w: u32, h: u32) -> Self {
        let [x, y] = self.at;
        Self {
            at: [
                x + super::centred(w, self.of[0]),
                y + super::centred(h, self.of[1]),
            ],
            of: [w, h],
            ..self
        }
    }
}

impl Default for SpriteFit {
    fn default() -> Self {
        Self {
            unit: [1.0; 2],
            anchor: [0.5; 2],
            uv: [1.0; 2],
            corner: 0.0,
            frames: Default::default(),
            part: None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct PointsDrawOp<'a> {
    pub points: &'a [DrawPoint],
    /// Disc edge softness, `0..=1`.
    pub feather: f32,
    /// The host Mix, `0..=1`, folded into the point's own coverage.
    pub mix: f32,
    /// The composition's camera, already scaled to this raster, or
    /// `None` on a 2D layer — where it is not the identity matrix but no
    /// matrix at all, so the positions' bits are left alone.
    pub projection: Option<[[f32; 4]; 3]>,
    /// The test happens in the vertex stage because that is the only place a
    /// host-built point set can meet a picture that exists only on the card.
    pub field: FieldTest,
    /// The seed the acceptance die is drawn from; unread under
    /// [`FieldTest::None`].
    pub seed: u32,
    /// Which coverage the quad is filled with — the kernel's own mode codes,
    /// matching `lumit_core::fx::points::RenderMode`: 0 a feathered disc (or a
    /// capsule, when a point's tail is not its head), 1 a **sprite**.
    pub mode: u32,
    /// The picture Sprite mode stamps. `None` in every other mode, and an unset
    /// one leaves the mode as the caller declared it: the *host* decides what an
    /// absent source means.
    pub sprite: Option<&'a wgpu::Texture>,
}

impl FxEngine {
    /// Draw a host-built set of points over a working texture, returning a new
    /// texture of the same size.
    ///
    /// `field` is the picture the rejection reads from — a bound matte's for
    /// Scatter, the Source layer's for Emit from image, or `None` for the
    /// input itself. Unread under [`FieldTest::None`].
    pub fn points_draw(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        field: Option<&wgpu::Texture>,
        op: &PointsDrawOp<'_>,
    ) -> wgpu::Texture {
        let out = points_copy(ctx, src, w, h);
        if op.points.is_empty() || op.mix <= 0.0 {
            return out;
        }
        let plain = SpriteFit::default();
        let ready = self.points_ready(ctx, src, w, h, field, op, None, &plain, None);
        self.points_lay(
            ctx,
            &out,
            &[ready],
            &self.particulate.draw,
            wgpu::LoadOp::Load,
        );
        out
    }

    /// Several draws over one copy of the picture, laid down in the order
    /// given, each with its own sprite and its own fit. Clone to points' draw:
    /// a run of stamps per layer, and no field test.
    pub fn points_draw_runs(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        runs: &[(PointsDrawOp<'_>, SpriteFit)],
    ) -> wgpu::Texture {
        self.points_draw_blended(ctx, src, w, h, runs, 0)
    }

    /// [`points_draw_runs`](Self::points_draw_runs), with the stamps of every
    /// run combining with each other by layer blend mode `blend` — an index
    /// into `lumit_core::model::BlendMode::ALL` — before they go over the
    /// picture together, as Particle blend does. Normal is
    /// `points_draw_runs` exactly.
    pub fn points_draw_blended(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        runs: &[(PointsDrawOp<'_>, SpriteFit)],
        blend: u32,
    ) -> wgpu::Texture {
        let out = points_copy(ctx, src, w, h);
        let runs = runs
            .iter()
            .filter(|(op, _)| !op.points.is_empty() && op.mix > 0.0);
        let ready = |(op, fit): &(PointsDrawOp<'_>, SpriteFit)| {
            self.points_ready(ctx, src, w, h, None, op, None, fit, None)
        };
        if blend == 0 {
            let ready: Vec<_> = runs.map(ready).collect();
            if ready.is_empty() {
                return out;
            }
            self.points_lay(
                ctx,
                &out,
                &ready,
                &self.particulate.draw,
                wgpu::LoadOp::Load,
            );
            return out;
        }
        // Any other mode: the stamps meet each other on a clear layer of
        // their own. Add is the card's own blending; every other mode goes
        // through the tiles, each run starting from the layer the one before
        // it left, so stamps of different pictures still meet.
        let mut layer: Option<wgpu::Texture> = None;
        if blend == particulate::BLEND_ADD {
            let clear = work_texture(ctx, w, h, "fx-points-layer");
            ctx.fills(&clear, w, h, &[]);
            let ready: Vec<_> = runs.map(ready).collect();
            self.points_lay(
                ctx,
                &clear,
                &ready,
                &self.particulate.blend.draw_add,
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            );
            layer = Some(clear);
        } else {
            for (op, fit) in runs {
                let run = self.points_ready(ctx, src, w, h, None, op, None, fit, Some(blend));
                layer = Some(self.points_tiles(ctx, &run, w, h, layer.as_ref()));
            }
        }
        let Some(layer) = layer else {
            return out;
        };
        let pipes = &self.particulate.blend;
        let empty = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-points-empty"),
            layout: &self.particulate.empty_layout,
            entries: &[],
        });
        let finish_bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-points-finish-bind"),
            layout: &pipes.finish_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 6,
                resource: wgpu::BindingResource::TextureView(
                    &layer.create_view(&Default::default()),
                ),
            }],
        });
        let view = out.create_view(&Default::default());
        let mut enc = ctx.encoder("fx-points-finish");
        let mut rp = particulate::draw_pass(&mut enc, &view, wgpu::LoadOp::Load);
        rp.set_pipeline(&pipes.finish);
        rp.set_bind_group(0, &empty, &[]);
        rp.set_bind_group(1, &empty, &[]);
        rp.set_bind_group(2, &finish_bind, &[]);
        rp.draw(0..3, 0..1);
        drop(rp);
        drop(enc);
        out
    }

    /// Which of `op`'s points the field keeps, one answer per point in order.
    ///
    /// The same vertex-stage test [`points_draw`](Self::points_draw) runs, read
    /// back, so a points stream made from the kept ones is the set the draw
    /// shows. Costs one small synchronous readback. A readback that fails
    /// keeps nothing, and in the browser build an earlier frame's answer
    /// stands in.
    pub fn points_stood(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        field: Option<&wgpu::Texture>,
        op: &PointsDrawOp<'_>,
    ) -> Vec<bool> {
        let count = op.points.len();
        if count == 0 || op.field == FieldTest::None {
            return vec![true; count];
        }
        // A kept point wrote white and a refused one nothing.
        self.points_probe(ctx, src, w, h, field, op)
            .unwrap_or_else(|| vec![[0.0; 4]; count])
            .iter()
            .map(|px| px.iter().any(|v| *v > 0.0))
            .collect()
    }

    /// The colour of `field` under each of `op`'s points, premultiplied RGBA,
    /// one per point in order. `None` reads `src`. A point off the picture
    /// reads its nearest edge. Costs one small readback, `None` if it failed.
    pub fn points_sampled(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        field: Option<&wgpu::Texture>,
        op: &PointsDrawOp<'_>,
    ) -> Option<Vec<[f32; 4]>> {
        let plain = PointsDrawOp {
            field: FieldTest::None,
            ..*op
        };
        self.points_probe(ctx, src, w, h, field, &plain)
    }

    /// One pixel per point, drawn by the vertex stage and read back: white or
    /// nothing under a field test, the field's own colour without one. `None`
    /// when the readback failed.
    fn points_probe(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        field: Option<&wgpu::Texture>,
        op: &PointsDrawOp<'_>,
    ) -> Option<Vec<[f32; 4]>> {
        let count = op.points.len();
        if count == 0 {
            return Some(Vec::new());
        }
        let pw = ((count as f64).sqrt().ceil() as u32).max(1);
        let ph = (count as u32).div_ceil(pw).max(1);
        let target = work_texture(ctx, pw, ph, "fx-points-stood");
        let plain = SpriteFit::default();
        let ready = self.points_ready(ctx, src, w, h, field, op, Some((pw, ph)), &plain, None);
        self.points_lay(
            ctx,
            &target,
            &[ready],
            &self.particulate.draw,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
        );

        let bytes = target.format().block_copy_size(None).unwrap_or(8);
        let padded = (pw * bytes).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fx-points-stood"),
            size: u64::from(padded) * u64::from(ph),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        // Hand over what the frame batch holds first, the pass above included.
        ctx.flush();
        let mut encoder = ctx.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(ph),
                },
            },
            target.size(),
        );
        ctx.submit([encoder.finish()]);
        // The browser build answers with what an earlier frame kept.
        let data = crate::device::read_buffer::<u8>(ctx, ("points-stood", count, w, h), &buffer);
        ctx.recycle(target);
        let data = data?;
        let mut read = vec![[0.0f32; 4]; count];
        for (i, out) in read.iter_mut().enumerate() {
            let at = (i as u32 / pw * padded + i as u32 % pw * bytes) as usize;
            let Some(px) = data.get(at..at + bytes as usize) else {
                continue;
            };
            for (c, v) in out.iter_mut().enumerate() {
                *v = match bytes {
                    16 => px
                        .get(c * 4..c * 4 + 4)
                        .and_then(|b| b.try_into().ok())
                        .map_or(0.0, f32::from_le_bytes),
                    8 => px
                        .get(c * 2..c * 2 + 2)
                        .and_then(|b| b.try_into().ok())
                        .map_or(0.0, |b| super::common::f16_to_f32(u16::from_le_bytes(b))),
                    _ => px.get(c).map_or(0.0, |b| f32::from(*b) / 255.0),
                };
            }
        }
        Some(read)
    }

    /// One set of points, sent to the card. A pixel per point when `probe` gives
    /// the target's size.
    #[allow(clippy::too_many_arguments)]
    fn points_ready(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        field: Option<&wgpu::Texture>,
        op: &PointsDrawOp<'_>,
        probe: Option<(u32, u32)>,
        fit: &SpriteFit,
        tiles: Option<u32>,
    ) -> Ready {
        use wgpu::util::DeviceExt;
        // No more points than the card takes in one buffer. Past that the
        // bind group is refused and the whole draw is lost without a word,
        // so the first that fit are drawn and the rest are left out.
        let most = ctx.device.limits().max_storage_buffer_binding_size as u64 / (STREAM_WORDS * 4);
        let points = usize::try_from(most)
            .ok()
            .and_then(|most| op.points.get(..most))
            .unwrap_or(op.points);
        let count = u32::try_from(points.len()).unwrap_or(u32::MAX);
        let cap = u64::from(count);
        let mut words = vec![0u32; (cap * STREAM_WORDS) as usize];
        // Half precision, as particulate.md §4 declares the colour region.
        let half = |v: f32| u32::from(half::f16::from_f32(v).to_bits());
        let mut rest = words.as_mut_slice();
        let mut region = |width: usize| {
            let (mine, after) = std::mem::take(&mut rest).split_at_mut(width * points.len());
            rest = after;
            mine
        };
        let (position, _) = (region(3), region(3));
        let (age, life, size, turn) = (region(1), region(1), region(1), region(1));
        let (colour, id, tail, stretch) = (region(2), region(2), region(3), region(2));
        pack(position, points, |pt| pt.position.map(f32::to_bits));
        pack(age, points, |pt| [pt.age.to_bits()]);
        pack(life, points, |pt| [pt.life.to_bits()]);
        // A probe asks who stood, whatever size they are drawn at.
        pack(size, points, |pt| {
            [if probe.is_some() { 1.0 } else { pt.size }.to_bits()]
        });
        pack(turn, points, |pt| [pt.rotation.to_bits()]);
        pack(colour, points, |pt| {
            let [r, g, b, a] = pt.colour.map(half);
            [r | (g << 16), b | (a << 16)]
        });
        pack(id, points, |pt| [pt.id, 0]);
        pack(tail, points, |pt| pt.tail.map(f32::to_bits));
        // Stored as the amount past 1, so a region nobody wrote reads as
        // unstretched. Particulate's own pass never writes it.
        pack(stretch, points, |pt| {
            pt.stretch.map(|s| (s - 1.0).to_bits())
        });
        let proj = op.projection.unwrap_or([[0.0; 4]; 3]);
        let mut u: ParticulateParams = bytemuck::Zeroable::zeroed();
        u.cap = count;
        u.seed = op.seed;
        u.feather = op.feather;
        u.mix = op.mix;
        u.mode = if probe.is_some() { 0 } else { op.mode };
        (u.probe_w, u.probe_h) = probe.unwrap_or((0, 0));
        u.target_w = w as f32;
        u.target_h = h as f32;
        u.sprite_w = op.sprite.map_or(1.0, |s| s.width() as f32) / fit.frames.cols() as f32;
        u.sprite_h = op.sprite.map_or(1.0, |s| s.height() as f32) / fit.frames.rows() as f32;
        if let Some(part) = fit.part {
            [u.sprite_w, u.sprite_h] = part.of.map(|v| v as f32);
            [u.part_x, u.part_y] = part.at;
            [u.part_w, u.part_h] = part.size;
        }
        u.sprite_time = fit.frames.time;
        u.sprite_count = fit.frames.count;
        u.sprite_cols = fit.frames.cols();
        u.sprite_rate = fit.frames.rate;
        u.proj0 = proj[0];
        u.proj1 = proj[1];
        u.proj2 = proj[2];
        u.project = u32::from(op.projection.is_some());
        u.field_mode = op.field.mode();
        u.field_invert = u32::from(matches!(op.field, FieldTest::Alpha { invert: true }));
        u.field_threshold = match op.field {
            FieldTest::Luma { threshold } => threshold.clamp(0.0, 1.0),
            _ => 0.0,
        };
        // Each as the amount past the plain square, so that nought is what
        // Particulate's own draw gets by never writing them.
        u.stamp_unit = [fit.unit[0] - 1.0, fit.unit[1] - 1.0];
        u.stamp_anchor = [fit.anchor[0] - 0.5, fit.anchor[1] - 0.5];
        u.stamp_uv = [fit.uv[0] - 1.0, fit.uv[1] - 1.0];
        u.stamp_corner = fit.corner;
        if let Some(blend) = tiles {
            u.blend = blend;
            u.pair_max = particulate::pair_max(count);
            u.scan_len = particulate::scan_len(count, w, h);
            u.tile_scale = particulate::tile_scale(w, h);
        }
        let ubuf = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-points-params"),
                contents: bytemuck::bytes_of(&u),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let stream = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-points-stream"),
                contents: bytemuck::cast_slice(&words),
                usage: wgpu::BufferUsages::STORAGE,
            });
        // The sprite Clone to points stamps, or the input picture in that slot
        // when nothing stamps at all — Disc mode never samples it. Beside it,
        // the rejection's own field: a bound matte's or a Source layer's
        // picture, or this effect's input when the row is unset.
        let view = op.sprite.unwrap_or(src).create_view(&Default::default());
        let field_view = field.unwrap_or(src).create_view(&Default::default());
        let draw = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-points-draw-bind"),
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
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&field_view),
                },
            ],
        });
        let empty = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-points-empty"),
            layout: &self.particulate.empty_layout,
            entries: &[],
        });
        let piles = match probe {
            Some(_) => vec![(count, 0.0)],
            None => piles(points, op, fit, (f64::from(w), f64::from(h)), pile(ctx)),
        };
        Ready {
            empty,
            draw,
            count,
            piles,
        }
    }

    fn points_tiles(
        &self,
        ctx: &GpuContext,
        run: &Ready,
        w: u32,
        h: u32,
        base: Option<&wgpu::Texture>,
    ) -> wgpu::Texture {
        use wgpu::util::DeviceExt;
        // The tiles read how many are drawn from word 1 of an indirect
        // draw's arguments, which a host-built set has to make.
        let args = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-points-args"),
                contents: bytemuck::cast_slice(&[6u32, run.count, 0, 0]),
                usage: wgpu::BufferUsages::STORAGE,
            });
        let mut enc = ctx.encoder("fx-points-tiles");
        let binds = [&run.empty, &run.draw];
        self.particulate_tiles(ctx, &mut enc, binds, &args, w, h, run.count, base)
    }

    fn points_lay(
        &self,
        ctx: &GpuContext,
        target: &wgpu::Texture,
        runs: &[Ready],
        pipeline: &wgpu::RenderPipeline,
        load: wgpu::LoadOp<wgpu::Color>,
    ) {
        let view = target.create_view(&Default::default());
        let lay = |some: &[(&Ready, std::ops::Range<u32>)], load| {
            let mut enc = ctx.encoder("fx-points-draw");
            let mut rp = particulate::draw_pass(&mut enc, &view, load);
            rp.set_pipeline(pipeline);
            for (run, points) in some {
                rp.set_bind_group(0, &run.empty, &[]);
                rp.set_bind_group(1, &run.draw, &[]);
                rp.draw(0..6, points.clone());
            }
        };
        let (mut some, mut laid, mut load) = (Vec::new(), 0.0, load);
        for run in runs {
            let mut from = 0;
            for &(to, px) in &run.piles {
                if laid + px > pile(ctx) && !some.is_empty() {
                    lay(&some, load);
                    ctx.flush();
                    if stop::stopping() {
                        stop::cut_short(true);
                        return;
                    }
                    some.clear();
                    (laid, load) = (0.0, wgpu::LoadOp::Load);
                }
                some.push((run, from..to));
                (laid, from) = (laid + px, to);
            }
        }
        lay(&some, load);
    }
}

pub(super) fn pile(ctx: &GpuContext) -> f64 {
    #[cfg(any(test, feature = "test-fixtures"))]
    if let Some(cut) = crate::test_support::cut() {
        return cut;
    }
    if ctx.unified_memory {
        PILE_SHARED
    } else {
        PILE_DISCRETE
    }
}

fn pack<const N: usize>(
    words: &mut [u32],
    points: &[DrawPoint],
    of: impl Fn(&DrawPoint) -> [u32; N] + Sync,
) {
    use rayon::prelude::*;
    const RUN: usize = 4096;
    words
        .par_chunks_mut(N * RUN)
        .zip(points.par_chunks(RUN))
        .for_each(|(words, points)| {
            for (word, pt) in words.chunks_exact_mut(N).zip(points) {
                word.copy_from_slice(&of(pt));
            }
        });
}

fn points_copy(ctx: &GpuContext, src: &wgpu::Texture, w: u32, h: u32) -> wgpu::Texture {
    let out = work_texture(ctx, w, h, "fx-points-out");
    ctx.fills(&out, w, h, &[src]);
    let mut enc = ctx.encoder("fx-points-copy");
    enc.copy_texture_to_texture(
        src.as_image_copy(),
        out.as_image_copy(),
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    drop(enc);
    out
}
