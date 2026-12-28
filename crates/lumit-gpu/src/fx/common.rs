use half::slice::{HalfBitsSliceExt, HalfFloatSliceExt};

use crate::{GpuContext, GpuError};

use super::new_work_texture;

pub(super) fn own_depth(ctx: &GpuContext, tex: &wgpu::Texture) -> wgpu::TextureFormat {
    match tex.format() {
        own @ (wgpu::TextureFormat::Rgba16Float | wgpu::TextureFormat::Rgba32Float) => own,
        _ => ctx.working(),
    }
}

pub fn upload_linear_f32(ctx: &GpuContext, rgba: &[f32], w: u32, h: u32) -> wgpu::Texture {
    let whole = |bytes: &[u8], per_texel: u32| {
        let tex = new_work_texture(ctx, w, h, "fx-upload");
        ctx.write_staged(&tex, bytes, w * per_texel);
        tex
    };
    match ctx.working() {
        wgpu::TextureFormat::Rgba8Unorm => {
            let byte = |v: &f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            return whole(&rgba.iter().map(byte).collect::<Vec<_>>(), 4);
        }
        wgpu::TextureFormat::Rgba32Float => return whole(bytemuck::cast_slice(rgba), 16),
        _ => {}
    }
    let line = w as usize * 4;
    if rgba.len() == line * h as usize {
        let tex = new_work_texture(ctx, w, h, "fx-upload");
        let narrow = |y: usize, to: &mut [u8]| {
            let from = rgba.get(y * line..(y + 1) * line).unwrap_or(&[]);
            match bytemuck::try_cast_slice_mut::<u8, u16>(to) {
                Ok(to) if to.len() == from.len() => to
                    .reinterpret_cast_mut::<half::f16>()
                    .convert_from_f32_slice(from),
                _ => {
                    for (to, v) in to.chunks_exact_mut(2).zip(from) {
                        to.copy_from_slice(&half::f16::from_f32(*v).to_ne_bytes());
                    }
                }
            }
        };
        if ctx.stage_rows(&tex, w * 8, narrow) {
            return tex;
        }
    }
    // The whole plane in one call. `half` narrows eight values an instruction
    // where the card's host has F16C, and rounds to nearest even either way, so
    // the bits are the ones the per-value loop gave. At 8K the loop was 294 ms.
    let mut halfs = vec![half::f16::ZERO; rgba.len()];
    convert_shared(&mut halfs, rgba);
    upload_linear_f16(ctx, halfs.reinterpret_cast(), w, h)
}

fn convert_shared(halfs: &mut [half::f16], rgba: &[f32]) {
    use rayon::prelude::*;
    const SHARE: usize = 1 << 18;
    halfs
        .par_chunks_mut(SHARE)
        .zip(rgba.par_chunks(SHARE))
        .for_each(|(halfs, rgba)| halfs.convert_from_f32_slice(rgba));
}

/// The same upload, for a caller that already holds the fp16 bits — one that
/// can produce them without an f32 plane in between. `halfs` is RGBA, four
/// per pixel.
pub fn upload_linear_f16(ctx: &GpuContext, halfs: &[u16], w: u32, h: u32) -> wgpu::Texture {
    let tex = super::new_texture_as(ctx, w, h, crate::WORKING_FORMAT, "fx-upload");
    ctx.write_staged(&tex, bytemuck::cast_slice(halfs), w * 8);
    tex
}

/// Upload a 3D colour LUT cube as an `rgba32float` 3D texture for
/// [`FxEngine::lut`]. `data` is `size³` RGB triplets, **red-fastest** (flat
/// index `r + g*size + b*size*size`, the layout `lumit_core::lut::Lut3d`
/// stores). Each triplet is padded to RGBA (alpha 1.0, unused) and written at
/// full f32 precision, so the shader's manual trilinear lookup reads the exact
/// samples the CPU oracle interpolates — the only fp16 rounding is then the
/// colour output at the working texture, matching the other tap-based kernels.
/// The `textureLoad` axis order `(x=r, y=g, z=b)` mirrors the red-fastest flat
/// index, so no transpose. `bytes_per_row = size*16` (four f32 channels),
/// `rows_per_image = size`, depth = size.
pub fn upload_lut_3d(ctx: &GpuContext, size: u32, data: &[[f32; 3]]) -> wgpu::Texture {
    let tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("fx-lut-3d"),
        size: wgpu::Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: size,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format: wgpu::TextureFormat::Rgba32Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let count = (size as usize)
        .saturating_mul(size as usize)
        .saturating_mul(size as usize);
    let mut rgba = vec![0f32; count * 4];
    for (i, c) in data.iter().take(count).enumerate() {
        rgba[i * 4] = c[0];
        rgba[i * 4 + 1] = c[1];
        rgba[i * 4 + 2] = c[2];
        rgba[i * 4 + 3] = 1.0;
    }
    ctx.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        bytemuck::cast_slice(&rgba),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size * 16),
            rows_per_image: Some(size),
        },
        wgpu::Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: size,
        },
    );
    tex
}

/// Upload a dense flow field (per-pixel `(u, v)` motion, raster pixels, plus a
/// per-pixel confidence `conf` in 0..1) as an `rgba32float` texture for
/// [`FxEngine::motion_blur`]. `u`, `v` and `conf` are row-major, one entry per
/// pixel (`w × h`). rgba32float, not the working fp16 format, so the kernel
/// reads the exact f32 vectors the CPU oracle integrates — the only fp16
/// rounding then is the colour taps, matching the other tap-based kernels.
/// Interleaved `[u, v, conf, 0]` per texel; `textureLoad` in the kernel reads
/// `.xy` for the motion and `.z` for the confidence (FX-19). Datamosh shares
/// this texture and reads only `.xy`, so a missing/uniform `conf` is harmless
/// to it. A short `conf` (fewer entries than pixels) reads as full confidence
/// where absent, so an older caller degrades to the plain smear.
pub fn upload_flow_field(
    ctx: &GpuContext,
    u: &[f32],
    v: &[f32],
    conf: &[f32],
    w: u32,
    h: u32,
) -> wgpu::Texture {
    let n = (w * h) as usize;
    let mut interleaved = vec![0f32; n * 4];
    for i in 0..n {
        interleaved[i * 4] = u.get(i).copied().unwrap_or(0.0);
        interleaved[i * 4 + 1] = v.get(i).copied().unwrap_or(0.0);
        interleaved[i * 4 + 2] = conf.get(i).copied().unwrap_or(1.0);
    }
    upload_flow_texels(ctx, &interleaved, w, h)
}

#[must_use]
pub fn flow_texture(ctx: &GpuContext, w: u32, h: u32) -> wgpu::Texture {
    super::work_texture_as(ctx, w, h, wgpu::TextureFormat::Rgba32Float, "fx-flow-field")
}

#[must_use]
pub fn work_picture(ctx: &GpuContext, w: u32, h: u32) -> wgpu::Texture {
    super::work_texture(ctx, w, h, "fx-flow-between")
}

/// [`upload_flow_field`] for a field already interleaved `[u, v, conf, 0]` per
/// texel, which goes to the card as it is. A short slice is padded with no
/// motion at full confidence rather than refused. Charged to the frame, as a
/// work texture is: a frame of Denoise uploads one for every neighbour.
pub fn upload_flow_texels(ctx: &GpuContext, texels: &[f32], w: u32, h: u32) -> wgpu::Texture {
    let n = (w * h) as usize * 4;
    let padded;
    let texels = if texels.len() >= n {
        texels.get(..n).unwrap_or_default()
    } else {
        padded = (0..n)
            .map(|i| {
                texels
                    .get(i)
                    .copied()
                    .unwrap_or(if i % 4 == 2 { 1.0 } else { 0.0 })
            })
            .collect::<Vec<f32>>();
        &padded
    };
    upload_table(ctx, texels, w, h, "fx-flow-field")
}

pub(super) fn upload_table(
    ctx: &GpuContext,
    texels: &[f32],
    w: u32,
    h: u32,
    label: &str,
) -> wgpu::Texture {
    ctx.charge_vram(crate::texture_bytes(wgpu::TextureFormat::Rgba32Float, w, h));
    let tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba32Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    ctx.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        bytemuck::cast_slice(texels),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(w * 16),
            rows_per_image: Some(h),
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    tex
}

/// Upload a per-pixel depth map (one value per pixel, row-major, `w × h`) as a
/// single-channel `r32float` texture for [`FxEngine::dof`]. r32float, not the
/// working fp16 format, so the kernel reads the exact f32 depths the CPU oracle
/// turns into circle-of-confusion radii — the only fp16 rounding is then the
/// colour taps, matching the flow-field and other tap-based kernels. Values are
/// depth in `[0, 1]` by convention (near..far), but the kernel clamps its ramp
/// so any finite input is defined. `textureLoad` in the kernel reads `.x`;
/// `bytes_per_row = w*4`.
pub fn upload_depth_map(ctx: &GpuContext, depth: &[f32], w: u32, h: u32) -> wgpu::Texture {
    let tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("fx-depth-map"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R32Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let n = (w * h) as usize;
    let mut data = vec![0f32; n];
    data[..n.min(depth.len())].copy_from_slice(&depth[..n.min(depth.len())]);
    ctx.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        bytemuck::cast_slice(&data),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(w * 4),
            rows_per_image: Some(h),
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    tex
}

#[cfg(not(target_arch = "wasm32"))]
pub fn readback_linear_f32(
    ctx: &GpuContext,
    tex: &wgpu::Texture,
    w: u32,
    h: u32,
) -> Result<Vec<f32>, GpuError> {
    if tex.format() != wgpu::TextureFormat::Rgba16Float {
        return crate::colour_readback::read_floats(ctx, tex);
    }
    read_planes(ctx, &[tex], w, h, |row, dst| row.convert_to_f32_slice(dst))?
        .pop()
        .ok_or_else(|| GpuError::Readback("missing plane".into()))
}

pub fn read_working_frames(
    ctx: &GpuContext,
    texs: &[&wgpu::Texture],
    w: u32,
    h: u32,
) -> Result<Vec<Vec<half::f16>>, GpuError> {
    #[cfg(not(target_arch = "wasm32"))]
    if texs
        .iter()
        .all(|tex| tex.format() == wgpu::TextureFormat::Rgba16Float)
    {
        return read_planes(ctx, texs, w, h, |row, dst| dst.copy_from_slice(row));
    }
    texs.iter()
        .map(|tex| {
            let pixels = readback_linear_f32(ctx, tex, w, h)?;
            let mut out = vec![half::f16::ZERO; pixels.len()];
            out.convert_from_f32_slice(&pixels);
            Ok(out)
        })
        .collect()
}

#[cfg(not(target_arch = "wasm32"))]
fn read_planes<T: Default + Clone + Send>(
    ctx: &GpuContext,
    texs: &[&wgpu::Texture],
    w: u32,
    h: u32,
    convert: impl Fn(&[half::f16], &mut [T]) + Sync,
) -> Result<Vec<Vec<T>>, GpuError> {
    if w == 0
        || h == 0
        || texs.is_empty()
        || texs.iter().any(|tex| {
            tex.width() < w || tex.height() < h || tex.format() != wgpu::TextureFormat::Rgba16Float
        })
    {
        return Err(GpuError::Readback("invalid working frame".into()));
    }
    use half::slice::HalfBitsSliceExt;
    use rayon::prelude::*;
    // Inside a frame batch every pass records into one shared encoder that is
    // submitted when the frame ends, and the copy below submits at once. Without
    // this it would run ahead of the drawing that filled the texture and read
    // back zeroes, which is the empty frame every OFX plugin was being handed.
    ctx.flush();

    let row_bytes = w * 8;
    let padded = row_bytes.div_ceil(256) * 256;
    let bytes = u64::from(padded) * u64::from(h);
    let per_batch = (ctx.device.limits().max_buffer_size / bytes) as usize;
    if per_batch == 0 {
        return Err(GpuError::Readback(
            "working frame exceeds device limit".into(),
        ));
    }
    let mut frames = Vec::with_capacity(texs.len());
    for batch in texs.chunks(per_batch) {
        let size = bytes * batch.len() as u64;
        ctx.charge_vram(size);
        let buf = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fx-readback"),
            size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("fx-readback-enc"),
            });
        for (index, tex) in batch.iter().enumerate() {
            enc.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &buf,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: index as u64 * bytes,
                        bytes_per_row: Some(padded),
                        rows_per_image: Some(h),
                    },
                },
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
        }
        ctx.submit([enc.finish()]);
        let slice = buf.slice(..);
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        ctx.device.poll(wgpu::Maintain::Wait);
        ctx.readable()?;
        rx.recv()
            .map_err(|e| GpuError::Readback(e.to_string()))?
            .map_err(|e| GpuError::Readback(e.to_string()))?;
        let data = slice.get_mapped_range();
        let bits: &[u16] =
            bytemuck::try_cast_slice(&data).map_err(|e| GpuError::Readback(e.to_string()))?;
        let halfs: &[half::f16] = bits.reinterpret_cast();
        for frame in halfs.chunks_exact((bytes / 2) as usize) {
            let mut out = vec![T::default(); (w * h * 4) as usize];
            frame
                .par_chunks_exact((padded / 2) as usize)
                .zip(out.par_chunks_exact_mut((row_bytes / 2) as usize))
                .with_min_len(32)
                .try_for_each(|(row, dst)| {
                    let row = row
                        .get(..dst.len())
                        .ok_or_else(|| GpuError::Readback("short readback row".into()))?;
                    convert(row, dst);
                    Ok(())
                })?;
            frames.push(out);
        }
    }
    Ok(frames)
}

/// The browser build's [`readback_linear_f32`], which can't wait: the last
/// copy of a texture this size that landed, and an error before one has
/// ([`crate::device::read`]). Type fill's region is the one reader there.
#[cfg(target_arch = "wasm32")]
pub fn readback_linear_f32(
    ctx: &GpuContext,
    tex: &wgpu::Texture,
    w: u32,
    h: u32,
) -> Result<Vec<f32>, GpuError> {
    let bytes = crate::device::read::texture(ctx, ("linear", w, h), tex)
        .ok_or_else(|| GpuError::Readback("nothing has landed yet".into()))?;
    Ok(match tex.format() {
        wgpu::TextureFormat::Rgba8Unorm => bytes.iter().map(|b| f32::from(*b) / 255.0).collect(),
        wgpu::TextureFormat::Rgba32Float => bytes
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .collect(),
        _ => bytes
            .chunks_exact(2)
            .map(|b| f16_to_f32(u16::from_le_bytes([b[0], b[1]])))
            .collect(),
    })
}

pub fn readback_shrunk(
    fx: &super::FxEngine,
    ctx: &GpuContext,
    tex: &wgpu::Texture,
    side: u32,
) -> Result<(Vec<f32>, u32, u32), GpuError> {
    let k = (f64::from(side) / f64::from(tex.width().min(tex.height()).max(1))).min(1.0);
    let at = |n: u32| ((f64::from(n) * k).round() as u32).max(1);
    let (w, h) = (at(tex.width()), at(tex.height()));
    let format = wgpu::TextureFormat::Rgba16Float;
    let small = super::work_texture_as(ctx, w, h, format, "fx-shrunk");
    let blit = fx
        .take_kept::<wgpu::util::TextureBlitter>()
        .unwrap_or_else(|| Box::new(wgpu::util::TextureBlitter::new(&ctx.device, format)));
    blit.copy(
        &ctx.device,
        &mut ctx.encoder("fx-shrink"),
        &tex.create_view(&Default::default()),
        &small.create_view(&Default::default()),
    );
    fx.keep(blit);
    let px = readback_linear_f32(ctx, &small, w, h);
    ctx.recycle(small);
    Ok((px?, w, h))
}

pub fn f16_bits(v: f32) -> u16 {
    half::f16::from_f32(v).to_bits()
}

pub fn f16_to_f32(bits: u16) -> f32 {
    half::f16::from_bits(bits).to_f32()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    /// Upload a plane of the awkward values and read it straight back: the
    /// largest half, both zeroes, a float too small to be a half at all, and
    /// negatives of each. Every channel returns the bits the per-value
    /// narrowing gives, and a width whose row is 264 bytes, not a multiple of
    /// 256, says the padding at the end of a row is skipped and not read as
    /// picture.
    #[test]
    fn a_padded_row_round_trips_to_the_same_bits() {
        let Some(ctx) = crate::test_support::lease() else {
            crate::no_adapter();
            return;
        };
        let (w, h) = (33u32, 5u32);
        let awkward = [
            65504.0f32, -65504.0, 0.0, -0.0, 1e-8, -1e-8, 1.0, -1.0, 6.1e-5, 0.333, -0.333, 1024.5,
        ];
        let src: Vec<f32> = (0..(w * h * 4) as usize)
            .map(|i| awkward[i % awkward.len()])
            .collect();
        let tex = upload_linear_f32(&ctx, &src, w, h);
        let out = readback_linear_f32(&ctx, &tex, w, h).unwrap();
        assert_eq!(out.len(), src.len());
        for (i, (got, want)) in out.iter().zip(&src).enumerate() {
            assert_eq!(
                got.to_bits(),
                f16_to_f32(f16_bits(*want)).to_bits(),
                "channel {i}: {want}"
            );
        }
    }

    #[test]
    fn a_picture_goes_up_and_comes_back_at_every_depth() {
        let Some(ctx) = crate::test_support::lease() else {
            crate::no_adapter();
            return;
        };
        let (w, h) = (33u32, 5u32);
        let src: Vec<f32> = (0..(w * h * 4) as usize)
            .map(|i| (i % 256) as f32 / 255.0)
            .collect();
        let halfs: Vec<u16> = src.iter().map(|v| f16_bits(*v)).collect();
        for bits in [8, 16, 32] {
            ctx.set_working_bits(bits);
            for tex in [
                upload_linear_f32(&ctx, &src, w, h),
                upload_linear_f16(&ctx, &halfs, w, h),
            ] {
                let out = readback_linear_f32(&ctx, &tex, w, h).unwrap();
                assert_eq!(out.len(), src.len());
                let held = read_working_frames(&ctx, &[&tex, &tex], w, h).unwrap();
                assert!(held.len() == 2 && held.iter().all(|f| f.len() == src.len()));
                let held = held.iter().flatten().map(|v| v.to_f32());
                for (got, want) in out.iter().copied().chain(held).zip(src.iter().cycle()) {
                    assert!((got - want).abs() < 6e-4, "{bits} bits: {got} for {want}");
                }
            }
        }
        ctx.set_working_bits(16);
    }
}

#[cfg(all(windows, feature = "desktop-vulkan"))]
#[allow(unsafe_code)]
pub mod shared;
