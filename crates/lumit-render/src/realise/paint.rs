use lumit_core::model::{BlendMode, LinearColour};
use lumit_core::paint::{apply_strokes, PaintMode, PaintStroke};

use super::Realiser;

impl Realiser<'_> {
    pub(super) fn paint_over(
        &self,
        tex: wgpu::Texture,
        natural_w: f64,
        natural_h: f64,
        strokes: &[PaintStroke],
        t: f64,
    ) -> wgpu::Texture {
        if strokes.is_empty() {
            return tex;
        }
        let (w, h) = (tex.width(), tex.height());
        let display = self
            .engine
            .display(&self.ctx, &tex, lumit_gpu::DisplayParams::NEUTRAL);
        let read = lumit_gpu::device::read_texture8(&self.ctx, self.engine, "paint", &display);
        let deep = lumit_gpu::fx::common::readback_linear_f32(&self.ctx, &tex, w, h);
        let (Ok(mut rgba), Ok(mut deep)) = (read, deep) else {
            // The read failed (a lost device, a surface gone). The unpainted
            // picture is the calm answer; engine crates do not panic.
            return tex;
        };
        // Strokes go on straight colour, as on every other layer's raster, and
        // the picture goes back premultiplied, as the rest of a comp's is.
        for px in rgba.chunks_exact_mut(4).filter(|p| p[3] > 0 && p[3] < 255) {
            let a = f32::from(px[3]) / 255.0;
            for c in &mut px[..3] {
                *c = lumit_core::pixels::srgb_encode(lumit_core::pixels::srgb_decode(*c) / a);
            }
        }
        let clear = rgba.clone();
        apply_strokes(&mut rgba, w, h, natural_w, natural_h, strokes, t);
        let whole = |stroke: &PaintStroke| PaintStroke {
            mode: PaintMode::Paint,
            blend: BlendMode::Normal,
            colour: LinearColour([1.0; 4]),
            ..stroke.clone()
        };
        let whole: Vec<_> = strokes.iter().map(whole).collect();
        let mut touched = vec![0; rgba.len()];
        apply_strokes(&mut touched, w, h, natural_w, natural_h, &whole, t);
        let marks = clear.chunks_exact(4).zip(rgba.chunks_exact(4));
        let picture = deep.chunks_exact_mut(4).zip(touched.chunks_exact(4));
        for ((px, touched), (was, now)) in picture.zip(marks) {
            if touched[3] == 0 {
                continue;
            }
            let [r, g, b, a] = [now[0], now[1], now[2], now[3]];
            if a < was[3] && was[..3] == now[..3] {
                let keep = f32::from(a) / f32::from(was[3]);
                px.iter_mut().for_each(|c| *c *= keep);
            } else {
                let a = f32::from(a) / 255.0;
                let [r, g, b] = [r, g, b].map(|c| lumit_core::pixels::srgb_decode(c) * a);
                px.copy_from_slice(&[r, g, b, a]);
            }
        }
        lumit_gpu::fx::common::upload_linear_f32(&self.ctx, &deep, w, h)
    }
}
