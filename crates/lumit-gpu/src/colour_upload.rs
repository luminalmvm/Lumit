use super::*;
use lumit_cache::pack;

/// The row length a curve table is uploaded at, matching `CURVE_WIDTH` in
/// `colour.wgsl`. A power of two, so the shader's wrap is a shift and a mask.
const CURVE_WIDTH: u32 = 1024;

/// `OcioParams` in `colour.wgsl`, laid out for the card.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct OcioParamsRaw {
    mode: u32,
    has_pre: u32,
    has_post: u32,
    shaper_kind: u32,
    shaper_a: f32,
    shaper_b: f32,
    shaper_c: f32,
    curve_last: f32,
    curve_rows: u32,
    cube_last: f32,
    _pad0: u32,
    _pad1: u32,
    matrix: [f32; 12],
}

impl OcioArtefact {
    #[must_use]
    pub fn curve(&self) -> &wgpu::Texture {
        &self.curve
    }

    /// The cube, red fastest.
    #[must_use]
    pub fn cube(&self) -> &wgpu::Texture {
        &self.cube
    }

    #[must_use]
    pub fn params(&self) -> &wgpu::Buffer {
        &self.params
    }
}

impl ColourEngine {
    /// Put a baked artefact on the graphics card (docs/impl/ocio.md §5.2–§5.3).
    ///
    /// `Rgba32Float` for both tables rather than fp16: the point of the whole
    /// design is that the CPU oracle and this shader read the *same numbers*,
    /// and rounding the table on the way here would put a conversion between
    /// them that the parity gate would then have to be loosened for. Four
    /// megabytes of texture is not worth a looser gate.
    pub fn upload_ocio(&self, ctx: &GpuContext, tables: &OcioTables) -> OcioArtefact {
        let shaper = match tables {
            OcioTables::Curves { shaper, .. } | OcioTables::Cube { shaper, .. } => *shaper,
        };
        let (shaper_kind, shaper_a, shaper_b, shaper_c) = match shaper {
            OcioShaper::Lg2 {
                min_log2,
                max_log2,
                offset,
            } => (0, min_log2, max_log2, offset),
            OcioShaper::Uniform { min, max } => (1, min, max, 0.0),
        };

        // One texel stands in for whichever table this mode does not read: a
        // shader's bindings must all be filled, and a dummy is less code than
        // a second bind group layout to avoid one.
        let stub_curve = vec![[0.0_f32; 3]; 1];
        let stub_cube = vec![[0.0_f32; 3]; 1];

        let (curve_data, curve_rows, curve_last, params_mode, has_pre, has_post, matrix) =
            match tables {
                OcioTables::Curves {
                    pre, matrix, post, ..
                } => {
                    let n = pre.as_ref().or(post.as_ref()).map_or(1, |c| c.len().max(1));
                    let rows = (n as u32).div_ceil(CURVE_WIDTH);
                    let per_stage = (rows * CURVE_WIDTH) as usize;
                    let mut data = vec![[0.0_f32; 3]; per_stage * 2];
                    for (slot, stage) in [(pre, 0_usize), (post, 1_usize)] {
                        if let Some(c) = slot {
                            let base = stage * per_stage;
                            for (i, s) in c.iter().enumerate().take(per_stage) {
                                data[base + i] = *s;
                            }
                        }
                    }
                    (
                        data,
                        rows,
                        (n.max(2) - 1) as f32,
                        1_u32,
                        u32::from(pre.is_some()),
                        u32::from(post.is_some()),
                        *matrix,
                    )
                }
                OcioTables::Cube { .. } => (
                    stub_curve,
                    1,
                    1.0,
                    2_u32,
                    0,
                    0,
                    [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
                ),
            };
        let (cube_size, cube_data) = match tables {
            OcioTables::Cube { size, data, .. } => (*size, data.clone()),
            OcioTables::Curves { .. } => (1, stub_cube),
        };

        let curve = upload_rgb_f32(
            ctx,
            "colour-ocio-curve",
            wgpu::TextureDimension::D2,
            wgpu::Extent3d {
                width: CURVE_WIDTH,
                height: curve_rows * 2,
                depth_or_array_layers: 1,
            },
            &curve_data,
        );
        let cube = upload_rgb_f32(
            ctx,
            "colour-ocio-cube",
            wgpu::TextureDimension::D3,
            wgpu::Extent3d {
                width: cube_size,
                height: cube_size,
                depth_or_array_layers: cube_size,
            },
            &cube_data,
        );
        let params = wgpu::util::DeviceExt::create_buffer_init(
            &ctx.device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("colour-ocio-params"),
                contents: bytemuck::bytes_of(&OcioParamsRaw {
                    mode: params_mode,
                    has_pre,
                    has_post,
                    shaper_kind,
                    shaper_a,
                    shaper_b,
                    shaper_c,
                    curve_last,
                    curve_rows,
                    cube_last: (cube_size.max(2) - 1) as f32,
                    _pad0: 0,
                    _pad1: 0,
                    matrix,
                }),
                usage: wgpu::BufferUsages::UNIFORM,
            },
        );
        let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("colour-ocio"),
            layout: &self.ocio_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(
                        &curve.create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(
                        &cube.create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: params.as_entire_binding(),
                },
            ],
        });
        OcioArtefact {
            bind,
            curve,
            cube,
            params,
        }
    }

    /// Upload already-linear 32-bit float RGBA (a decoded OpenEXR frame).
    ///
    /// **In plain terms.** An eight-bit frame arrives with the sRGB curve
    /// baked in and a pass on the card has to undo it. A float frame does not:
    /// its numbers are scene-linear already. So this hands back a texture that
    /// is *finished* — there is no decode to run, and the linearise pass is
    /// skipped rather than being made to do nothing.
    ///
    /// The texture is `Rgba32Float` where the card will filter one, so a depth
    /// pass keeps the precision it was written with. Where it will not, the
    /// samples are narrowed to half and the texture is [`WORKING_FORMAT`] —
    /// still every stop above white, still no decode, just the precision the
    /// hardware is willing to sample. The picture is softer on such a card
    /// rather than absent, which is the rule the whole engine follows.
    ///
    /// It carries the same usages a linearise output carries, so it stands in
    /// for one everywhere: sampled by the compositor, read back by the oracle,
    /// drawn into by an effect that works in place.
    pub fn upload_float_frame(
        &self,
        ctx: &GpuContext,
        rgba: &[u8],
        width: u32,
        height: u32,
    ) -> wgpu::Texture {
        let full = ctx
            .device
            .features()
            .contains(wgpu::Features::FLOAT32_FILTERABLE);
        let format = if full {
            wgpu::TextureFormat::Rgba32Float
        } else {
            WORKING_FORMAT
        };
        let narrowed;
        let (data, bytes_per_row) = if full {
            (rgba, width * 16)
        } else {
            narrowed = rgba
                .chunks_exact(4)
                .flat_map(|b| {
                    let v = <[u8; 4]>::try_from(b).map_or(0.0, f32::from_le_bytes);
                    half::f16::from_f32(v).to_le_bytes()
                })
                .collect::<Vec<u8>>();
            (narrowed.as_slice(), width * 8)
        };
        let texture = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("frame-linear-float"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        ctx.write_staged(&texture, data, bytes_per_row);
        texture
    }

    pub fn upload_srgb8(
        &self,
        ctx: &GpuContext,
        rgba: &[u8],
        width: u32,
        height: u32,
    ) -> wgpu::Texture {
        let texture = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("frame-srgb8"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: SRGB_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            // So an OCIO input transform can read the raw code values instead
            // of letting the hardware decode them as sRGB first (5.2).
            view_formats: &[wgpu::TextureFormat::Rgba8Unorm],
        });
        ctx.write_staged(&texture, rgba, width * 4);
        texture
    }
}

impl ColourEngine {
    /// Upload display-encoded bytes back into a display texture — the way UP the
    /// cache ladder (docs/06 §5.1: "promotes RAM→VRAM").
    ///
    /// **Why this has to exist.** Every other path here makes pixels *from* a
    /// composite. A frame held as bytes in the RAM tier, or read back off disk,
    /// has no way to reach the screen without one of these: the zero-copy Viewer
    /// presents by copying one texture into another, so bytes alone cannot be
    /// shown and a demoted frame would simply be composited again — which makes
    /// the tiers below VRAM worth nothing.
    ///
    /// `bgra` picks the channel order the bytes are in, matching
    /// [`Self::display`] / [`Self::display_bgra_through`], so a frame goes back up in the
    /// order it came down and no per-frame swizzle is needed. The usages are the
    /// ones a present and a further read-back need (`COPY_SRC`), so an uploaded
    /// frame behaves exactly like a freshly composited one.
    pub fn upload_display8(
        &self,
        ctx: &GpuContext,
        bytes: &[u8],
        width: u32,
        height: u32,
        bgra: bool,
    ) -> Option<wgpu::Texture> {
        // A payload that is not exactly one frame is refused before anything is
        // made: a texture of no width stops the program, and an engine crate
        // does not stop the program (docs/14).
        if !pack::is_plain(bytes, width, height) && !pack::is_whole(bytes, width, height) {
            return None;
        }
        let texture = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("frame-display8-upload"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: Self::display8_format(bgra),
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        self.write_display8(ctx, &texture, bytes, width, height)
            .then_some(texture)
    }

    /// The pixel format [`Self::upload_display8`] gives a frame of each channel
    /// order. A pool of textures for re-use must compare formats, thus the
    /// choice is stated once here and not in each caller.
    #[must_use]
    pub fn display8_format(bgra: bool) -> wgpu::TextureFormat {
        if bgra {
            wgpu::TextureFormat::Bgra8UnormSrgb
        } else {
            SRGB_FORMAT
        }
    }

    /// Write display-encoded bytes into a texture that already exists — the
    /// re-use path for [`Self::upload_display8`].
    ///
    /// A new texture for each promoted frame means one allocation on the
    /// graphics card for each frame that playback goes past, and each one is
    /// 8 MB at 1080p. A texture that came out of the cache has the correct size
    /// and format for the next frame, thus the caller keeps it and writes over
    /// it. The queue keeps the two operations in order: a write always occurs
    /// after the copies that were sent before it.
    ///
    /// `false` when the payload is not exactly one frame of the given size, or
    /// when the texture is a different size. The caller must then make a new
    /// texture. A short payload is refused because `write_texture` stops the
    /// program if you give it too few bytes, and an engine crate does not stop
    /// the program (docs/14).
    #[must_use]
    pub fn write_display8(
        &self,
        ctx: &GpuContext,
        texture: &wgpu::Texture,
        bytes: &[u8],
        width: u32,
        height: u32,
    ) -> bool {
        if texture.width() != width || texture.height() != height {
            return false;
        }
        if !self.write_packed8(ctx, texture, bytes) {
            let Some(pixels) = pack::pixels(bytes, width, height) else {
                return false;
            };
            ctx.write_staged(texture, &pixels, width * 4);
        }
        ctx.submit(std::iter::empty());
        true
    }
}

const CHUNK: u64 = 32 << 20;
const STAGING: u64 = 256 << 20;
const COPY_EACH: u64 = 1 << 20;

fn apart(run: impl FnOnce() + Send) {
    static POOL: std::sync::OnceLock<Option<rayon::ThreadPool>> = std::sync::OnceLock::new();
    let pool = POOL.get_or_init(|| {
        let build = rayon::ThreadPoolBuilder::new().num_threads(4);
        let named = build.thread_name(|_| "lumit-upload".into());
        named.build().ok().filter(|_| !cfg!(target_arch = "wasm32"))
    });
    match pool {
        Some(pool) => pool.install(run),
        None => run(),
    }
}

pub(crate) struct Chunk {
    buffer: wgpu::Buffer,
    used: u64,
    _held: lumit_budget::Reservation,
}

#[derive(Default)]
pub(crate) struct Ring {
    spare: Vec<Chunk>,
    bytes: u64,
}

#[derive(Default)]
pub(crate) struct Staged {
    written: Vec<Chunk>,
    sent: Vec<Chunk>,
}

impl GpuContext {
    pub(crate) fn write_staged(&self, texture: &wgpu::Texture, data: &[u8], bytes_per_row: u32) {
        if self.stage(texture, data, bytes_per_row) {
            return;
        }
        self.queue.write_texture(
            texture.as_image_copy(),
            data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bytes_per_row),
                rows_per_image: Some(texture.height()),
            },
            texture.size(),
        );
    }

    fn stage(&self, texture: &wgpu::Texture, data: &[u8], bytes_per_row: u32) -> bool {
        let whole = u64::from(bytes_per_row) * u64::from(texture.height());
        let row = bytes_per_row as usize;
        data.len() as u64 == whole
            && self.stage_rows(texture, bytes_per_row, |y, to| {
                if let Some(from) = data.get(y * row..(y + 1) * row) {
                    to.copy_from_slice(from);
                }
            })
    }

    pub(crate) fn stage_rows(
        &self,
        texture: &wgpu::Texture,
        bytes_per_row: u32,
        write: impl Fn(usize, &mut [u8]) + Sync,
    ) -> bool {
        let rows = texture.height();
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded = bytes_per_row.div_ceil(align) * align;
        let need = u64::from(padded) * u64::from(rows);
        let whole = u64::from(bytes_per_row) * u64::from(rows);
        if need == 0 || need > STAGING / 2 || self.recording() || self.device_lost() {
            return false;
        }
        let Some((buffer, at)) = self.staging_room(need) else {
            return false;
        };
        {
            use rayon::prelude::*;
            let mut view = buffer.slice(at..at + need).get_mapped_range_mut();
            let (padded, row) = (padded as usize, bytes_per_row as usize);
            let line = |(y, to): (usize, &mut [u8])| {
                if let Some(to) = to.get_mut(..row) {
                    write(y, to);
                }
            };
            if whole < 2 * COPY_EACH {
                view.chunks_exact_mut(padded).enumerate().for_each(line);
            } else {
                let view = &mut *view;
                apart(|| {
                    view.par_chunks_exact_mut(padded)
                        .enumerate()
                        .with_min_len((COPY_EACH as usize).div_ceil(row))
                        .for_each(line);
                });
            }
        }
        self.encoder("upload").copy_buffer_to_texture(
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: at,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(rows),
                },
            },
            texture.as_image_copy(),
            texture.size(),
        );
        true
    }

    pub(crate) fn staging_room(&self, need: u64) -> Option<(wgpu::Buffer, u64)> {
        {
            let mut staged = self.staged.try_borrow_mut().ok()?;
            if let Some(chunk) = staged.written.last_mut() {
                let at = chunk
                    .used
                    .next_multiple_of(u64::from(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT));
                if at + need <= chunk.buffer.size() {
                    chunk.used = at + need;
                    return Some((chunk.buffer.clone(), at));
                }
            }
        }
        let mut chunk = match self.spare_chunk(need) {
            Some(chunk) => chunk,
            None => {
                self.flush_paced();
                self.spare_chunk(need)?
            }
        };
        chunk.used = need;
        let buffer = chunk.buffer.clone();
        self.staged.try_borrow_mut().ok()?.written.push(chunk);
        Some((buffer, 0))
    }

    fn spare_chunk(&self, need: u64) -> Option<Chunk> {
        let size = need.max(CHUNK);
        {
            let mut ring = self.staging.lock().ok()?;
            if let Some(i) = ring.spare.iter().position(|c| c.buffer.size() >= need) {
                return Some(ring.spare.swap_remove(i));
            }
            while ring.bytes + size > STAGING {
                let small = ring.spare.pop()?;
                ring.bytes = ring.bytes.saturating_sub(small.buffer.size());
            }
            ring.bytes += size;
        }
        let held = self.ledger.try_reserve(lumit_budget::Tier::Ram, size);
        let chunk = held.map(|held| Chunk {
            buffer: self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("upload-staging"),
                size,
                usage: wgpu::BufferUsages::MAP_WRITE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: true,
            }),
            used: 0,
            _held: held,
        });
        if chunk.is_none() {
            if let Ok(mut ring) = self.staging.lock() {
                ring.bytes = ring.bytes.saturating_sub(size);
            }
        }
        chunk
    }

    pub(crate) fn unmap_staging(&self) {
        let Ok(mut staged) = self.staged.try_borrow_mut() else {
            return;
        };
        let written = std::mem::take(&mut staged.written);
        for chunk in &written {
            chunk.buffer.unmap();
        }
        staged.sent.extend(written);
    }

    pub(crate) fn return_staging(&self) {
        if !self.frame.try_borrow().is_ok_and(|f| f.is_none()) {
            return;
        }
        let Ok(mut staged) = self.staged.try_borrow_mut() else {
            return;
        };
        for mut chunk in std::mem::take(&mut staged.sent) {
            chunk.used = 0;
            let ring = std::sync::Arc::clone(&self.staging);
            let buffer = chunk.buffer.clone();
            buffer
                .slice(..)
                .map_async(wgpu::MapMode::Write, move |done| {
                    if let Ok(mut ring) = ring.lock() {
                        match done {
                            Ok(()) => ring.spare.push(chunk),
                            Err(_) => ring.bytes = ring.bytes.saturating_sub(chunk.buffer.size()),
                        }
                    }
                });
        }
    }

    pub(crate) fn let_go_of_staging(&self) {
        if self.ledger.pressure(lumit_budget::Tier::Ram) == lumit_budget::Pressure::Easy {
            return;
        }
        let spare = self.staging.lock().map(|mut ring| {
            let spare = std::mem::take(&mut ring.spare);
            let bytes: u64 = spare.iter().map(|c| c.buffer.size()).sum();
            ring.bytes = ring.bytes.saturating_sub(bytes);
            spare
        });
        drop(spare);
    }
}
