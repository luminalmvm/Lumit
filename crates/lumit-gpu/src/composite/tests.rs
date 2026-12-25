use super::*;

mod place_matrix;

fn bare(texture: &wgpu::Texture, size: (f32, f32)) -> CompositeLayer<'_> {
    CompositeLayer {
        texture,
        size,
        position: (0.0, 0.0),
        anchor: (0.0, 0.0),
        scale: (100.0, 100.0),
        rotation_deg: 0.0,
        opacity: 100.0,
        matte: None,
        blend: Blend::Normal,
        z: 0.0,
        rotation_x_deg: 0.0,
        rotation_y_deg: 0.0,
        three_d: false,
        layer_mask: None,
        pre: None,
        premultiplied: false,
    }
}

fn solid_linear(
    ctx: &GpuContext,
    colour: &ColourEngine,
    rgba8: [u8; 4],
    w: u32,
    h: u32,
) -> wgpu::Texture {
    let px: Vec<u8> = std::iter::repeat_n(rgba8, (w * h) as usize)
        .flatten()
        .collect();
    let src = colour.upload_srgb8(ctx, &px, w, h);
    colour.linearise(ctx, &src)
}

fn srgb_encode(linear: f64) -> f64 {
    if linear <= 0.003_130_8 {
        12.92 * linear
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    }
}
fn srgb_decode(encoded: f64) -> f64 {
    if encoded <= 0.040_45 {
        encoded / 12.92
    } else {
        ((encoded + 0.055) / 1.055).powf(2.4)
    }
}

































fn rotated_quad<'a>(tex: &'a wgpu::Texture, size: f32, deg: f32) -> CompositeLayer<'a> {
    CompositeLayer {
        position: (size * 0.5, size * 0.5),
        anchor: (size * 0.5, size * 0.5),
        scale: (60.0, 60.0),
        rotation_deg: deg,
        ..bare(tex, (size, size))
    }
}

fn partial_alphas(px: &[f32]) -> usize {
    px.chunks_exact(4)
        .filter(|t| t[3] > 0.01 && t[3] < 0.99)
        .count()
}

mod compositing;
mod perceptual;
