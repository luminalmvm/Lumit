use crate::{ColourEngine, GpuContext, SRGB_FORMAT, WORKING_FORMAT};
pub(super) mod spans;

impl ColourEngine {
    pub fn upload_srgb8(
        &self,
        ctx: &GpuContext,
        rgba: &[u8],
        width: u32,
        height: u32,
    ) -> wgpu::Texture {
        let texture = ctx.make_texture(&wgpu::TextureDescriptor {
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
            view_formats: &[wgpu::TextureFormat::Rgba8Unorm],
        });
        let pitch = width as usize * 4;
        let write = |[left, top, right, bottom]: [usize; 4]| {
            let begin = top * pitch + left * 4;
            ctx.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    origin: wgpu::Origin3d {
                        x: left as u32,
                        y: top as u32,
                        z: 0,
                    },
                    ..texture.as_image_copy()
                },
                &rgba[begin..],
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * 4),
                    rows_per_image: None,
                },
                wgpu::Extent3d {
                    width: (right - left) as u32,
                    height: (bottom - top) as u32,
                    depth_or_array_layers: 1,
                },
            );
        };
        let (w, h) = (width as usize, height as usize);
        if w == 0 || h == 0 || rgba.len() < pitch.saturating_mul(h) {
            return texture;
        }
        if let Some(regions) = nonzero_regions(rgba, w, h) {
            regions.into_iter().for_each(write);
        } else {
            ctx.write_staged(&texture, &rgba[..pitch * h], width * 4);
        }
        texture
    }
}

fn nonzero_regions(bytes: &[u8], w: usize, h: usize) -> Option<Vec<[usize; 4]>> {
    use rayon::prelude::*;
    const SIDE: usize = 128;
    let pitch = w * 4;
    if w * h < 1024 * 1024 || w < SIDE || h < SIDE {
        return None;
    }
    if (1..=16).all(|i| bytes[(h * i / 17) * pitch + (w * (i * 7 % 17) / 17) * 4 + 3] != 0) {
        return None;
    }
    let bands: Vec<_> = bytes[..pitch * h]
        .par_chunks(pitch * SIDE)
        .map(|band| {
            let mut spans = Vec::new();
            let mut first = None;
            for left in (0..w).step_by(SIDE) {
                let right = (left + SIDE).min(w);
                let empty = band
                    .chunks_exact(pitch)
                    .all(|row| row[left * 4..right * 4] == [0u8; SIDE * 4][..(right - left) * 4]);
                if empty {
                    if let Some(x) = first.take() {
                        spans.push((x, left));
                    }
                } else if first.is_none() {
                    first = Some(left);
                }
            }
            if let Some(x) = first {
                spans.push((x, w));
            }
            spans
        })
        .collect();
    let mut regions: Vec<[usize; 4]> = Vec::new();
    let mut area = 0;
    for (i, mut spans) in bands.into_iter().enumerate() {
        let top = i * SIDE;
        let bottom = (top + SIDE).min(h);
        if bottom == h && !spans.is_empty() {
            spans.clear();
            spans.push((0, w));
        }
        for (left, right) in spans {
            area += (right - left) * (bottom - top);
            if area > w * h / 2 || regions.len() >= 128 {
                return None;
            }
            if let Some(prev) = regions
                .iter_mut()
                .rev()
                .find(|r| r[3] == top && r[0] == left && r[2] == right)
            {
                prev[3] = bottom;
            } else {
                regions.push([left, top, right, bottom]);
            }
        }
    }
    Some(regions)
}

pub(super) fn float_frame(ctx: &GpuContext, rgba: &[u8], width: u32, height: u32) -> wgpu::Texture {
    let full = ctx
        .device
        .features()
        .contains(wgpu::Features::FLOAT32_FILTERABLE);
    let format = if full {
        wgpu::TextureFormat::Rgba32Float
    } else {
        WORKING_FORMAT
    };
    let texture = ctx.make_texture(&wgpu::TextureDescriptor {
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
    if full {
        ctx.write_staged(&texture, rgba, width * 16);
        return texture;
    }
    let narrow = |from: &[u8], to: &mut [u8]| {
        for (to, from) in to.chunks_exact_mut(2).zip(from.chunks_exact(4)) {
            let v = <[u8; 4]>::try_from(from).map_or(0.0, f32::from_le_bytes);
            to.copy_from_slice(&half::f16::from_f32(v).to_le_bytes());
        }
    };
    let row = width as usize * 16;
    let staged = rgba.len() == row * height as usize
        && ctx.stage_rows(&texture, width * 8, |y, to| {
            narrow(rgba.get(y * row..(y + 1) * row).unwrap_or_default(), to);
        });
    if !staged {
        let mut halfs = vec![0; rgba.len() / 2];
        narrow(rgba, &mut halfs);
        ctx.write_staged(&texture, &halfs, width * 8);
    }
    texture
}
