use super::*;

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

/// One RGB table as an `Rgba32Float` texture, alpha padded and unread.
fn upload_rgb_f32(
    ctx: &GpuContext,
    label: &str,
    dimension: wgpu::TextureDimension,
    size: wgpu::Extent3d,
    data: &[[f32; 3]],
) -> wgpu::Texture {
    let tex = ctx.make_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension,
        format: wgpu::TextureFormat::Rgba32Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let count =
        (size.width as usize) * (size.height as usize) * (size.depth_or_array_layers as usize);
    let mut rgba = vec![0f32; count * 4];
    for (i, c) in data.iter().take(count).enumerate() {
        rgba[i * 4] = c[0];
        rgba[i * 4 + 1] = c[1];
        rgba[i * 4 + 2] = c[2];
        rgba[i * 4 + 3] = 1.0;
    }
    ctx.queue.write_texture(
        tex.as_image_copy(),
        bytemuck::cast_slice(&rgba),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.width * 16),
            rows_per_image: Some(size.height),
        },
        size,
    );
    tex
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
        upload::float_frame(ctx, rgba, width, height)
    }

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
    /// [`Self::display`] / [`Self::display_bgra`], so a frame goes back up in the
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
        let want = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        if want == 0 || bytes.len() != want {
            return None;
        }
        let texture = ctx.display8_texture(width, height, bgra)?;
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
        let Some(want) = (width as usize)
            .checked_mul(height as usize)
            .and_then(|px| px.checked_mul(4))
        else {
            return false;
        };
        if want == 0
            || bytes.len() != want
            || texture.width() != width
            || texture.height() != height
        {
            return false;
        }
        ctx.write_staged(texture, bytes, width * 4);
        ctx.submit(std::iter::empty());
        true
    }
}
